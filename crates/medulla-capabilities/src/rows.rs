//! The graph rows a method names: which it reads, changes, deletes and creates.
//!
//! This is the one list. The row rule of a write, the commit of a small write and the row rule of
//! a read all take the rows from here. Every variant has an entry: a new method does not compile
//! without one.

use std::collections::BTreeSet;

use medulla_query_types::wire::BatchOperation;
use serde_json::Value;

use medulla_protocol_types::protocol::Method;

/// The ids of the rows one method names. An id may stand in more than one set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MethodRows {
    /// Rows read to decide or to compute the result; both ends of an edge are among them.
    pub reads: BTreeSet<String>,
    /// Rows changed when the graph holds them.
    pub changes: BTreeSet<String>,
    /// Rows removed. The edges of a removed row are removed with it.
    pub deletes: BTreeSet<String>,
    /// Rows created when the graph does not hold them. `CreateNodeIfAbsent` leaves a stored row
    /// as it is, so its id is not among `changes`; the id of `AddNode` is.
    pub creates: BTreeSet<String>,
    /// Rows whose embedding is written.
    pub embeddings: BTreeSet<String>,
}

impl MethodRows {
    /// Whether the write moves a counter the engine keeps in a row of its own: a memory row
    /// changes the usage of the tenant it is stored for, which the method does not name.
    pub fn moves_a_counter(&self) -> bool {
        [&self.changes, &self.deletes, &self.creates]
            .into_iter()
            .flatten()
            .any(|id| id.starts_with(MEMORY_ROW_PREFIX))
    }

    /// The rows of `self` and `other`.
    fn and(mut self, other: Self) -> Self {
        self.reads.extend(other.reads);
        self.changes.extend(other.changes);
        self.deletes.extend(other.deletes);
        self.creates.extend(other.creates);
        self.embeddings.extend(other.embeddings);
        self
    }
}

/// The id prefix of a memory row.
const MEMORY_ROW_PREFIX: &str = "memory:";

/// What is known about the rows of a method before it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowsOf {
    /// The method touches these rows and no other.
    Known(MethodRows),
    /// The rows follow from the graph, a query or a result: only the run shows them.
    NotKnownBeforehand,
    /// The method keeps records of the engine (a queue, a registry, a profile) under a rule of
    /// its own. The rows of the callers are not its subject.
    EngineRecords,
    /// Nobody has stated the rows yet. Only a `System` identity may commit such a write.
    Unclassified,
}

fn ids<'a>(ids: impl IntoIterator<Item = &'a String>) -> BTreeSet<String> {
    ids.into_iter().cloned().collect()
}

fn reads<'a>(rows: impl IntoIterator<Item = &'a String>) -> RowsOf {
    RowsOf::Known(MethodRows {
        reads: ids(rows),
        ..MethodRows::default()
    })
}

/// Rows a method reads and changes when the graph holds them.
fn changes<'a>(rows: impl IntoIterator<Item = &'a String>) -> RowsOf {
    let rows = ids(rows);
    RowsOf::Known(MethodRows {
        reads: rows.clone(),
        changes: rows,
        ..MethodRows::default()
    })
}

/// A row that is written whole, whether the graph holds it or not.
fn puts(id: &String) -> MethodRows {
    MethodRows {
        changes: ids([id]),
        creates: ids([id]),
        ..MethodRows::default()
    }
}

fn batch_rows(operations: &[BatchOperation]) -> Result<RowsOf, String> {
    let mut rows = MethodRows::default();
    for operation in operations {
        match method_rows(&Method::from(operation))? {
            RowsOf::Known(named) => rows = rows.and(named),
            other => return Ok(other),
        }
    }
    Ok(RowsOf::Known(rows))
}

fn batch_update_rows(operations_msgpack: &[u8]) -> Result<RowsOf, String> {
    let operations: Vec<Value> = medulla_types::msgpack::decode_bounded(
        operations_msgpack,
        medulla_types::msgpack::MsgpackLimits::new(
            medulla_types::msgpack::MAX_PROPERTY_BYTES,
            medulla_types::msgpack::MAX_PROPERTY_ITEMS,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    )
    .map_err(|_| "INVALID_ARGUMENT: the batch operations do not decode".to_string())?;
    let mut rows = MethodRows::default();
    for operation in &operations {
        rows = rows.and(batch_update_row(operation)?);
    }
    Ok(RowsOf::Known(rows))
}

fn batch_update_row(operation: &Value) -> Result<MethodRows, String> {
    let named = |key: &str| {
        operation
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("INVALID_ARGUMENT: a batch operation lacks '{key}'"))
    };
    let mut rows = MethodRows::default();
    match named("op")?.as_str() {
        "add_node" | "upsert_node" => rows = puts(&named("id")?),
        "remove_node" => rows.deletes.extend([named("id")?]),
        "add_edge" | "upsert_edge" | "remove_edge" => {
            rows.reads.extend([named("source")?, named("target")?]);
        }
        "add_embedding" => rows.embeddings.extend([named("id")?]),
        "declare_embedding_space" => {}
        _ => return Err("INVALID_ARGUMENT: unknown batch operation".to_string()),
    }
    Ok(rows)
}

/// The rows a method names. An `Err` is a payload that does not decode.
pub fn method_rows(method: &Method) -> Result<RowsOf, String> {
    Ok(match method {
        Method::GetNodeProperties { node_id } => reads([node_id]),
        Method::AddNode { node_id, .. } => RowsOf::Known(puts(node_id)),
        Method::CreateNodeIfAbsent { node_id, .. } => RowsOf::Known(MethodRows {
            creates: ids([node_id]),
            ..MethodRows::default()
        }),
        Method::RemoveNode { node_id } => RowsOf::Known(MethodRows {
            deletes: ids([node_id]),
            ..MethodRows::default()
        }),
        Method::CompareAndSetNodeFields { node_id, .. }
        | Method::Reinforce { node_id, .. }
        | Method::DecayNode { node_id, .. }
        | Method::SetPose { node_id, .. } => changes([node_id]),
        Method::DecayMemories { ids, .. } => changes(ids),
        Method::TouchNodes { node_ids } => changes(node_ids),
        Method::AddEmbedding { node_id, .. } => RowsOf::Known(MethodRows {
            embeddings: ids([node_id]),
            ..MethodRows::default()
        }),
        Method::AddEdge {
            source_id,
            target_id,
            ..
        }
        | Method::RemoveEdge {
            source_id,
            target_id,
            ..
        }
        | Method::InvalidateEdge {
            source_id,
            target_id,
            ..
        } => reads([source_id, target_id]),
        Method::SupersedeEdge {
            source_id,
            target_id,
            prior_source,
            prior_target,
            ..
        } => reads([source_id, target_id, prior_source, prior_target]),
        Method::Batch { operations } => batch_rows(operations)?,
        Method::BatchUpdate { operations_msgpack } => batch_update_rows(operations_msgpack)?,
        // They write no row.
        Method::ClearLedger | Method::DeclareEmbeddingSpace { .. } => {
            RowsOf::Known(MethodRows::default())
        }
        Method::ClaimNext { .. }
        | Method::CreateSummaryNode { .. }
        | Method::Consolidate { .. }
        | Method::EvictBelow { .. }
        | Method::Maintain { .. }
        | Method::AddSceneObject { .. }
        | Method::Reparent { .. }
        | Method::StartTrajectory { .. }
        | Method::AppendStep { .. }
        | Method::ClearGraph
        | Method::DecaySweep { .. }
        | Method::PruneByLifecycle { .. }
        | Method::CompactNodesByType { .. }
        | Method::FromMsgpack { .. }
        | Method::Reconcile { .. }
        | Method::ApplyMutation { .. }
        | Method::ApplyLedger { .. }
        | Method::RunDatalogReasoning { .. }
        | Method::RunTemporalRules { .. }
        | Method::Sql { .. }
        | Method::CypherQuery { .. }
        | Method::LiveArtifactPut { .. }
        | Method::LiveArtifactRefresh { .. }
        | Method::StoredQueryPut { .. }
        | Method::StoredQueryRetire { .. }
        | Method::StoredQueryCall { .. }
        | Method::ApproveEntityLink { .. }
        | Method::EncodeDocument { .. } => RowsOf::NotKnownBeforehand,
        Method::AddTriples { .. } | Method::RemoveTriples { .. } | Method::DropNamedGraph => {
            RowsOf::NotKnownBeforehand
        }
        Method::GraphQl { .. } => RowsOf::NotKnownBeforehand,
        Method::GraphLearnFit { .. } | Method::GraphLearnPredict { .. } => {
            RowsOf::NotKnownBeforehand
        }
        Method::MineAnomaly { .. }
        | Method::MineAssociate { .. }
        | Method::MineCausalImpact { .. }
        | Method::MineClassifyPredict { .. }
        | Method::MineCluster { .. }
        | Method::MineCommunity { .. }
        | Method::MineEntityResolve { .. }
        | Method::MineForecast { .. }
        | Method::MineOntologyGap { .. }
        | Method::MineProcess { .. }
        | Method::MineReduce { .. }
        | Method::MineRetrievalQuality { .. }
        | Method::MineRiskPropagation { .. }
        | Method::MineRootCause { .. }
        | Method::MineSequence { .. }
        | Method::MineSubgraph { .. }
        | Method::MineText { .. } => RowsOf::NotKnownBeforehand,
        Method::MiningPipelinePredict { .. }
        | Method::MiningPipelineServe { .. }
        | Method::MiningPipelineTrain { .. } => RowsOf::NotKnownBeforehand,
        Method::ArchitectureModelImport { .. }
        | Method::ArgumentMapPut { .. }
        | Method::AssistantProfile { .. }
        | Method::BusHeartbeat { .. }
        | Method::BusRegister { .. }
        | Method::DomainPack { .. }
        | Method::GraphSchema { .. }
        | Method::HarnessEdit { .. }
        | Method::IcvConfigure { .. }
        | Method::IndexHarnessSessionBatch { .. }
        | Method::MemoryRemember { .. }
        | Method::NlQueryCorrect { .. }
        | Method::ObservationState { .. }
        | Method::Participant { .. }
        | Method::PolicySourceBind { .. }
        | Method::ProcessCompile { .. }
        | Method::ProcessDocumentImport { .. }
        | Method::ProcessModelDeploy { .. }
        | Method::ProcessModelImport { .. }
        | Method::RetentionCleanupRun { .. }
        | Method::RetrievalFeedbackRecord { .. }
        | Method::SchemaProjections { .. }
        | Method::SourceSync { .. }
        | Method::SyncMemorySnapshotStore { .. }
        | Method::WorkflowRegistry { .. } => RowsOf::EngineRecords,
        Method::BindQueue { .. }
        | Method::BrokerAck { .. }
        | Method::BrokerAckTag { .. }
        | Method::BrokerConsume { .. }
        | Method::BrokerNackTag { .. }
        | Method::BrokerReject { .. }
        | Method::BrokerRenewTag { .. }
        | Method::DeclareExchange { .. }
        | Method::DeclareQueue { .. }
        | Method::DeleteExchange { .. }
        | Method::Publish { .. }
        | Method::PublishConfirmed { .. }
        | Method::PublishEx { .. }
        | Method::PublishIdempotent { .. }
        | Method::StreamCommitOffset { .. }
        | Method::StreamDeclare { .. }
        | Method::StreamPublish { .. }
        | Method::StreamTrim { .. }
        | Method::SweepExpired { .. }
        | Method::UnbindQueue { .. } => RowsOf::EngineRecords,
        Method::FinanceAlertRaise { .. }
        | Method::FinanceFactorRecord { .. }
        | Method::FinanceOrderPromote { .. }
        | Method::FinanceOrderStage { .. }
        | Method::FinanceReceiptTransition { .. }
        | Method::FinanceRecordPut { .. } => RowsOf::EngineRecords,
        #[cfg(feature = "modality-serving")]
        Method::ServedModality { .. } => RowsOf::EngineRecords,
        Method::HasNode { .. }
        | Method::GetNodes
        | Method::GetNodesByLabel { .. }
        | Method::ClaimWorkItem { .. }
        | Method::AcquireCapacity { .. }
        | Method::RenewCapacity { .. }
        | Method::ReleaseCapacity { .. }
        | Method::StartCapacity { .. }
        | Method::RevokeCapacity { .. }
        | Method::ReclaimExpiredCapacity { .. }
        | Method::ReconcileCapacity { .. }
        | Method::CapacityStatus { .. }
        | Method::UpdateCapacityCell { .. }
        | Method::ThrottleCapacityCell { .. }
        | Method::SubmitWorkItem { .. }
        | Method::AgentLibrary { .. }
        | Method::AgentGraph { .. }
        | Method::AgentComponent { .. }
        | Method::AgentTemplate { .. }
        | Method::SemanticIndex { .. }
        | Method::KgDelegate { .. }
        | Method::SubmitWorkItems { .. }
        | Method::MintWorkItemClaimCapability { .. }
        | Method::VerifyWorkItemClaimCapability { .. }
        | Method::RenewWorkItemLease { .. }
        | Method::CommitWorkItemResult { .. }
        | Method::CancelWorkItem { .. }
        | Method::RecoverWorkItemLease { .. }
        | Method::DeleteRunCheckpoints { .. }
        | Method::DeferWorkItem { .. }
        | Method::CasWorkItemMetadata { .. }
        | Method::ReserveWorkItemResources { .. }
        | Method::ReleaseWorkItemResources { .. }
        | Method::ReclaimWorkItemResources { .. }
        | Method::QueryWorkItemReservation { .. }
        | Method::ResourceReservationStatus { .. }
        | Method::UpdateResourceHost { .. }
        | Method::ReserveDevelopmentLane { .. }
        | Method::RenewDevelopmentLane { .. }
        | Method::ObserveDevelopmentLane { .. }
        | Method::FinishDevelopmentLane { .. }
        | Method::CleanupDevelopmentLane { .. }
        | Method::QueryDevelopmentLane { .. }
        | Method::DevelopmentLaneStatus { .. }
        | Method::UpdateDevelopmentLaneQuota { .. }
        | Method::SummaryChildren { .. }
        | Method::SummariesAtLevel { .. }
        | Method::WorldTransform { .. }
        | Method::SceneChildren { .. }
        | Method::DiscountedReturn { .. }
        | Method::BestTrajectory { .. }
        | Method::GetNodePropertiesBatch { .. }
        | Method::HasNodesBatch { .. }
        | Method::NodeCount
        | Method::NodeCountBySource
        | Method::EmbeddingSpaceGet { .. }
        | Method::NodeIds
        | Method::HasEdge { .. }
        | Method::GetEdges
        | Method::GetEdgesPage { .. }
        | Method::GetEdgeProperties { .. }
        | Method::GetEdgePropertiesBatch { .. }
        | Method::EdgeCount
        | Method::InDegree { .. }
        | Method::OutDegree { .. }
        | Method::GetPredecessors { .. }
        | Method::GetSuccessors { .. }
        | Method::GetNeighbors { .. }
        | Method::GetNeighborsBatch { .. }
        | Method::UnionGetNodeProperties { .. }
        | Method::UnionGetNodesByLabel { .. }
        | Method::UnionGetNeighbors { .. }
        | Method::TopologicalSort
        | Method::FindCycle
        | Method::GetShortestPath { .. }
        | Method::GetBlastRadius { .. }
        | Method::DegreeCentrality { .. }
        | Method::DegreeCentralityAll
        | Method::BetweennessCentrality
        | Method::PageRank { .. }
        | Method::PersonalizedPageRank { .. }
        | Method::ConnectedComponents
        | Method::StronglyConnectedComponents
        | Method::MinimumSpanningTree
        | Method::CommunityDetection { .. }
        | Method::CommunityDetectEphemeral { .. }
        | Method::MineTopology { .. }
        | Method::GraphColoring
        | Method::ComputeSimilarityEdges { .. }
        | Method::ResolveCandidates { .. }
        | Method::ClusterHierarchyRefresh { .. }
        | Method::ClusterHierarchyClusters { .. }
        | Method::ClusterHierarchyExpand { .. }
        | Method::GetContextView { .. }
        | Method::MultiGraphBatchUpdate { .. }
        | Method::Metrics
        | Method::EvictLRU { .. }
        | Method::ToMsgpack
        | Method::GetLedger
        | Method::GetSubgraph { .. }
        | Method::GetNeighborhood { .. }
        | Method::Fork
        | Method::DiffAgainst { .. }
        | Method::ApplyChangeEnvelope { .. }
        | Method::ApplyChangeEnvelopes { .. }
        | Method::ApplyChangeEnvelopeDraft { .. }
        | Method::ApplyChangeEnvelopeDrafts { .. }
        | Method::GetChangeEnvelope { .. }
        | Method::GetContentVersion { .. }
        | Method::GetChangeCursor { .. }
        | Method::CreateGraph { .. }
        | Method::DeleteGraph { .. }
        | Method::ListGraphs
        | Method::Reshard { .. }
        | Method::CatalogAssign { .. }
        | Method::CatalogReassign { .. }
        | Method::CatalogRemove { .. }
        | Method::CatalogList
        | Method::RebalancePlan { .. }
        | Method::RebalanceExecute { .. }
        | Method::RaftAddLearner { .. }
        | Method::RaftChangeMembership { .. }
        | Method::ClusterMembers
        | Method::RegisterServer { .. }
        | Method::ListRegisteredServers { .. }
        | Method::FleetCatalog { .. }
        | Method::PlacementRoute { .. }
        | Method::PlacementAdmin { .. }
        | Method::Backup { .. }
        | Method::Restore { .. }
        | Method::ReleaseHold { .. }
        | Method::CreateChannel { .. }
        | Method::JoinChannel { .. }
        | Method::LeaveChannel { .. }
        | Method::CloseChannel { .. }
        | Method::SendMessage { .. }
        | Method::GetChannelMessages { .. }
        | Method::ListChannels
        | Method::GetChannelMembers { .. }
        | Method::Ping
        | Method::EngineCapabilities
        | Method::Health
        | Method::IngestWorkerStatus
        | Method::Shutdown
        | Method::CancelRequest { .. }
        | Method::Vf2SubgraphMatch { .. }
        | Method::ParseFile { .. }
        | Method::ParseFiles { .. }
        | Method::IndexRepository { .. }
        | Method::ObserveScreen { .. }
        | Method::SemanticSearch { .. }
        | Method::Discover { .. }
        | Method::RetrievalContextSearch { .. }
        | Method::IndexlessRetrieve { .. }
        | Method::SynthesizeSearchTask { .. }
        | Method::MatchOntologyTerms { .. }
        | Method::BatchL2Normalize { .. }
        | Method::FinanceOptimizePortfolio { .. }
        | Method::FinanceRiskParity { .. }
        | Method::FinanceBlackLitterman { .. }
        | Method::FinanceEfficientFrontier { .. }
        | Method::DsLinearRegression { .. }
        | Method::DsKMeans { .. }
        | Method::DsPca { .. }
        | Method::DsComputeStats { .. }
        | Method::DsTrainTestSplit { .. }
        | Method::DsSoftmax { .. }
        | Method::DsLogSoftmax { .. }
        | Method::DsCrossEntropy { .. }
        | Method::DsDpoLoss { .. }
        | Method::DsGrpoSurrogate { .. }
        | Method::DsKlDivergence { .. }
        | Method::DsAdamStep { .. }
        | Method::DsSgdStep { .. }
        | Method::FinanceVar { .. }
        | Method::FinanceCvar { .. }
        | Method::FinanceMaxDrawdown { .. }
        | Method::FinanceDrawdownSeries { .. }
        | Method::FinanceDownsideDeviation { .. }
        | Method::FinanceRiskMetrics { .. }
        | Method::FinanceMonteCarloVar { .. }
        | Method::FinanceStressTest { .. }
        | Method::FinanceSignalDecay { .. }
        | Method::FinanceCombineAlphas { .. }
        | Method::FinanceCrossSectionalRank { .. }
        | Method::FinanceMomentum { .. }
        | Method::FinanceMeanReversion { .. }
        | Method::FinanceTwap { .. }
        | Method::FinanceVwap { .. }
        | Method::FinanceMarketImpact { .. }
        | Method::FinancePairsTrading { .. }
        | Method::FinanceAvellanedaStoikov { .. }
        | Method::FinanceGltQuotes { .. }
        | Method::FinanceLogitQuotes { .. }
        | Method::FinanceGlostenMilgromSpread { .. }
        | Method::FinanceExpectedPnlRate { .. }
        | Method::FinanceBreakevenAlpha { .. }
        | Method::FinanceOfiSeries { .. }
        | Method::FinanceMicropriceSeries { .. }
        | Method::FinanceVpinPm { .. }
        | Method::FinanceHawkesMle { .. }
        | Method::FinanceHardimanBouchaud { .. }
        | Method::FinanceKyleLambda { .. }
        | Method::FinanceSurveillanceRisk { .. }
        | Method::FinanceKellyFraction { .. }
        | Method::FinancePositionSize { .. }
        | Method::FinanceDistributionShift { .. }
        | Method::FinancePatternClassify { .. }
        | Method::FinanceAmlScreen { .. }
        | Method::FinanceCapitalRatios { .. }
        | Method::FinanceExpectedLoss { .. }
        | Method::FinanceSettlementChain { .. }
        | Method::FinanceRegimeChain { .. }
        | Method::FinanceExecutionSchedule { .. }
        | Method::FinanceMarketMakingQuote { .. }
        | Method::FinancePairsSignal { .. }
        | Method::FinanceFactorRank { .. }
        | Method::WalletKeyTrustGet { .. }
        | Method::FinanceBayesianKelly { .. }
        | Method::FinancePosteriorCredibleInterval { .. }
        | Method::FinanceMarkovTransitionMatrix { .. }
        | Method::FinanceOrderBookImbalance { .. }
        | Method::FinanceQueueImbalance { .. }
        | Method::FinanceRealizedVolTick { .. }
        | Method::FinanceSpreadReversion { .. }
        | Method::FinanceAlphaCombinationEngine { .. }
        | Method::FinanceConvergenceGate { .. }
        | Method::FinanceEmpiricalKelly { .. }
        | Method::FinanceSabrImpliedVol { .. }
        | Method::FinanceSabrSmile { .. }
        | Method::FinanceSabrCalibrate { .. }
        | Method::RegisterIdentity { .. }
        | Method::GetIdentity { .. }
        | Method::GraphOwnershipPlan { .. }
        | Method::GetDelegationRecord { .. }
        | Method::CheckAccess { .. }
        | Method::CheckResourceAccess { .. }
        | Method::RbacAdmin { .. }
        | Method::RbacElevation { .. }
        | Method::GovernedChange { .. }
        | Method::Identity { .. }
        | Method::ApplyMultisigMutation { .. }
        | Method::NlQuery { .. }
        | Method::NlQueryExplain { .. }
        | Method::NlQueryPlan { .. }
        | Method::ApproveSourceQuery { .. }
        | Method::VerifySourceQueryApproval { .. }
        | Method::StoredQueryGet { .. }
        | Method::StoredQueryList { .. }
        | Method::ContextCompile { .. }
        | Method::ViewportQuery { .. }
        | Method::ResolveViewportSelection { .. }
        | Method::CorpusRetrieve { .. }
        | Method::CodeContext { .. }
        | Method::CodeNavigation { .. }
        | Method::CodeHealthSweep { .. }
        | Method::Diagnose { .. }
        | Method::EncodedDocumentSearch { .. }
        | Method::ProjectionRead { .. }
        | Method::BeginTxn { .. }
        | Method::TxnAddNode { .. }
        | Method::TxnRemoveNode { .. }
        | Method::TxnAddEdge { .. }
        | Method::TxnRemoveEdge { .. }
        | Method::TxnCas { .. }
        | Method::TxnAddEmbedding { .. }
        | Method::TxnBlobRef { .. }
        | Method::TxnAddMeasurement { .. }
        | Method::Commit { .. }
        | Method::Rollback { .. }
        | Method::TsAppend { .. }
        | Method::TsRange { .. }
        | Method::TsAsofJoin { .. }
        | Method::TsWindow { .. }
        | Method::TsGapFill { .. }
        | Method::TsEvict { .. }
        | Method::TsDeleteSeries { .. }
        | Method::TsListSeries
        | Method::TsDefineSeries { .. }
        | Method::TsDefineStateSpace { .. }
        | Method::ShaclValidate { .. }
        | Method::RdfStageChunk { .. }
        | Method::RdfStageCommit { .. }
        | Method::OntologyInspect { .. }
        | Method::OntologyCanonicalHash { .. }
        | Method::IcvViolations { .. }
        | Method::ShexValidate { .. }
        | Method::LiveArtifactGet { .. }
        | Method::ArgumentMapGet { .. }
        | Method::ArgumentMapEvaluate { .. }
        | Method::AgentAssemble { .. }
        | Method::CapabilityCoverage { .. }
        | Method::AgentExecutionAnswer { .. }
        | Method::RevisionProposalList { .. }
        | Method::GuardrailEntailment { .. }
        | Method::DecisionCommit { .. }
        | Method::Decide { .. }
        | Method::DecisionFit { .. }
        | Method::DecisionEval { .. }
        | Method::DecisionLog { .. }
        | Method::CorrectionRecord { .. }
        | Method::KnowledgeFlag { .. }
        | Method::KnowledgeCuration { .. }
        | Method::FrictionReport { .. }
        | Method::SkillTelemetry { .. }
        | Method::FailureIngest { .. }
        | Method::Usage { .. }
        | Method::FeatureLedger { .. }
        | Method::Claims { .. }
        | Method::Loops { .. }
        | Method::BeliefRevise { .. }
        | Method::PublishSkillPackage { .. }
        | Method::Solve { .. }
        | Method::ConnectorPack { .. }
        | Method::ArchitectureView { .. }
        | Method::ArchitectureModelExport { .. }
        | Method::ProcessDocumentExport { .. }
        | Method::ProcessModelExport { .. }
        | Method::SourceIngest { .. }
        | Method::SourceIngestStatus { .. }
        | Method::MeasureIngestThroughput { .. }
        | Method::VerifyIngestReadback { .. }
        | Method::WriteBack { .. }
        | Method::ConceptLineage { .. }
        | Method::GraphSchemaList
        | Method::GraphSchemaGet { .. }
        | Method::GraphSchemaClasses { .. }
        | Method::MutationOutbox { .. }
        | Method::EdgeIndex { .. }
        | Method::EdgeSearch { .. }
        | Method::ColumnLineage { .. }
        | Method::CrossSourceQuestion { .. }
        | Method::SupplyChainImpact { .. }
        | Method::CatalogUsage { .. }
        | Method::CatalogRead { .. }
        | Method::RecordRelease { .. }
        | Method::RecordGateVerdict { .. }
        | Method::FileDefect { .. }
        | Method::TransitionDefect { .. }
        | Method::GetDefect { .. }
        | Method::LandingPolicyPut { .. }
        | Method::RecordDeployment { .. }
        | Method::DeployRecordPut { .. }
        | Method::DeployRecordGet { .. }
        | Method::DeployRecordList { .. }
        | Method::ApprovalGateResolve { .. }
        | Method::GoalList { .. }
        | Method::GoalIterations { .. }
        | Method::GoalControl { .. }
        | Method::ConnectorRuns { .. }
        | Method::ConnectorRunRecord { .. }
        | Method::ConnectorRunGet { .. }
        | Method::SourceConnectionGet { .. }
        | Method::SourceConnectionList { .. }
        | Method::SourceConnectionControl { .. }
        | Method::SourceMappingGet { .. }
        | Method::SourceMappingControl { .. }
        | Method::GoalPut { .. }
        | Method::ProposalPut { .. }
        | Method::ProposalList { .. }
        | Method::SpecQuestion { .. }
        | Method::LifecycleTrace { .. }
        | Method::DeliveryOpen { .. }
        | Method::DeliveryFeedback { .. }
        | Method::DeliveryReport { .. }
        | Method::DeliveryStatus { .. }
        | Method::DeliveryList { .. }
        | Method::DeliveryStop { .. }
        | Method::DeliveryRetry { .. }
        | Method::DeliveryRespond { .. }
        | Method::TriageDefect { .. }
        | Method::SchemaDriftList { .. }
        | Method::SchemaDriftGet { .. }
        | Method::SchemaRepairPropose { .. }
        | Method::SchemaRepairApprove { .. }
        | Method::SpecStatus { .. }
        | Method::ProposalDecide { .. }
        | Method::ProjectModeSet { .. }
        | Method::ProjectModeGet { .. }
        | Method::ConfigLayers { .. }
        | Method::SourceCoverage { .. }
        | Method::GitExportPack { .. }
        | Method::GitRefsList { .. }
        | Method::ParticipantRead { .. }
        | Method::PublishRunCheckpoint { .. }
        | Method::GetRunCheckpoint { .. }
        | Method::PublishCurrentPlan { .. }
        | Method::GetCurrentPlan { .. }
        | Method::GetSessionUsage { .. }
        | Method::GetShardWriterWidth { .. }
        | Method::GetRunWorkItem { .. }
        | Method::GetWorkItem { .. }
        | Method::ListWorkItemTransitions { .. }
        | Method::MarkWorkItemEffectStarted { .. }
        | Method::RecordEffectReceipt { .. }
        | Method::SubmitAdmittedRequest { .. }
        | Method::GetEffectReceipt { .. }
        | Method::GetAdmittedRequest { .. }
        | Method::TraceCritique { .. }
        | Method::ListWorkItems { .. }
        | Method::GetWorkItemOutcome { .. }
        | Method::IssueHostStartGrant { .. }
        | Method::IssueControlLease { .. }
        | Method::TransitionControlLease { .. }
        | Method::GetControlLease { .. }
        | Method::FreshnessFeed { .. }
        | Method::PolicyEvolution { .. }
        | Method::PolicyEvolutionStore { .. }
        | Method::ListControlLeases { .. }
        | Method::GapUpsert { .. }
        | Method::GapTransition { .. }
        | Method::GapSettle { .. }
        | Method::WorkOfferPut { .. }
        | Method::GapGet { .. }
        | Method::GapList { .. }
        | Method::TelemetryDerive { .. }
        | Method::GetTelemetrySnapshot { .. }
        | Method::StandardsDrift { .. }
        | Method::RunTraceExport { .. }
        | Method::RunMetrics { .. }
        | Method::UsageLiveLimits
        | Method::NodeBody { .. }
        | Method::IncidentRecordAnomaly { .. }
        | Method::IncidentCorrelate { .. }
        | Method::IncidentEvidence { .. }
        | Method::IncidentRelatedClaims { .. }
        | Method::IncidentSetStatus { .. }
        | Method::QualityRulePut { .. }
        | Method::ClassificationClaim { .. }
        | Method::Glossary { .. }
        | Method::CredentialReceipt { .. }
        | Method::Stewardship { .. }
        | Method::DashboardAsset { .. }
        | Method::ActionRegister { .. }
        | Method::ActionSubmit { .. }
        | Method::ActionList { .. }
        | Method::LineageIngest { .. }
        | Method::NumericEvaluate { .. }
        | Method::RetireSealedRecord { .. }
        | Method::EnrichDocument { .. }
        | Method::BundleExport { .. }
        | Method::BundleImport { .. }
        | Method::SemanticEnrich { .. }
        | Method::SelectWebPages { .. }
        | Method::CreateBranch { .. }
        | Method::BranchWrite { .. }
        | Method::BranchDiff { .. }
        | Method::BranchMerge { .. }
        | Method::BranchReadAt { .. }
        | Method::SubmitChangeset { .. }
        | Method::RevertChangeset { .. }
        | Method::SubmitSymbolEdit { .. }
        | Method::ImportGitHistory { .. }
        | Method::IngestEnqueue { .. }
        | Method::IngestQueueDepth { .. }
        | Method::ReadTree { .. }
        | Method::SetPathGrant { .. }
        | Method::ListPathGrants { .. }
        | Method::ReadPathHistory { .. }
        | Method::ReadBlame { .. }
        | Method::BisectStep { .. }
        | Method::ContextFacts { .. }
        | Method::ReadSpan { .. }
        | Method::AtomContext { .. }
        | Method::OpenGraphSnapshot
        | Method::GraphLiveLimits
        | Method::ReadGraphChanges { .. }
        | Method::BusRoster { .. }
        | Method::MeetingTranscriptRevision { .. }
        | Method::MeetingSummaryContext { .. }
        | Method::MeetingSummaryCommit { .. }
        | Method::MeetingTranscriptRead { .. }
        | Method::MeetingSummaryGet { .. }
        | Method::DocumentDelete { .. }
        | Method::DataPrepDeclare { .. }
        | Method::DataPrepDeclarationRead { .. }
        | Method::TranscriptRead { .. }
        | Method::OntologySlice { .. }
        | Method::OntologySample { .. }
        | Method::ProposalRevise { .. }
        | Method::CompetencyCheck { .. }
        | Method::ExplainFact { .. }
        | Method::QuarantineRead { .. }
        | Method::ReadMemorySnapshot { .. }
        | Method::ListMemorySnapshots { .. }
        | Method::SyncMemorySnapshot { .. }
        | Method::MemoryRecall { .. }
        | Method::MemoryExport { .. }
        | Method::DataProductRegister { .. }
        | Method::AccessRequestOpen { .. }
        | Method::AccessRequestDecide { .. }
        | Method::DescribeContract { .. }
        | Method::Introspect { .. }
        | Method::Profile { .. }
        | Method::TaskQueueEnqueue { .. }
        | Method::TaskQueueClaim { .. }
        | Method::TaskQueueRenew { .. }
        | Method::TaskQueueAck { .. }
        | Method::StartSourceDrain { .. }
        | Method::SourceDrainStatus { .. }
        | Method::DeadLetterList { .. }
        | Method::DeadLetterRedrive { .. }
        | Method::GetSchedulerConfig
        | Method::WorkerRegister { .. }
        | Method::WorkerHeartbeat { .. }
        | Method::AdmitWorkerTask { .. }
        | Method::DowntimeSelections { .. }
        | Method::SetSchedulerConfig { .. }
        | Method::SchemaContext { .. }
        | Method::AwaitWatermark { .. }
        | Method::PutObservation { .. }
        | Method::BookmarkSemanticSearch { .. }
        | Method::CodeExplanationRead { .. }
        | Method::CodeExplanationNotes { .. }
        | Method::DesignSkillSequenceRead { .. }
        | Method::DesignArtifactRead { .. }
        | Method::BookmarkRelations { .. } => RowsOf::Unclassified,
        Method::StreamRead { .. } | Method::StreamCommittedOffset { .. } => RowsOf::Unclassified,
        Method::AuditVerify
        | Method::AuditAppend { .. }
        | Method::AuditReadEvent { .. }
        | Method::AuditList { .. }
        | Method::ObserverAppend { .. }
        | Method::ObserverList { .. }
        | Method::AuditProveInclusion { .. } => RowsOf::Unclassified,
        Method::ResourceStatsPage { .. } => RowsOf::Unclassified,
        Method::DsFitEstimator { .. } | Method::DsPredictEstimator { .. } => RowsOf::Unclassified,
        Method::FinanceMatchOrders { .. }
        | Method::FinanceProfitAttribution { .. }
        | Method::FinanceForensicReport { .. }
        | Method::FinanceRecordGet { .. }
        | Method::FinanceReceiptList { .. }
        | Method::FinanceAccountProject { .. }
        | Method::FinancePerformance { .. }
        | Method::RegimeForecast { .. }
        | Method::RegimeSizingInput { .. }
        | Method::FinanceOrderReceiptGet { .. }
        | Method::FinanceOrderLimitCheck { .. }
        | Method::FinanceMarket { .. }
        | Method::FinanceSignalModels { .. } => RowsOf::Unclassified,
        #[cfg(feature = "jobs")]
        Method::AnalyticsJob { .. } => RowsOf::Unclassified,
        #[cfg(feature = "statechart")]
        Method::Statechart { .. } => RowsOf::Unclassified,
        #[cfg(feature = "quantum")]
        Method::Quantum { .. } => RowsOf::Unclassified,
        #[cfg(feature = "asr-native")]
        Method::Asr { .. } => RowsOf::Unclassified,
        #[cfg(feature = "viz")]
        Method::Viz { .. } => RowsOf::Unclassified,
        #[cfg(feature = "knowledge-batch")]
        Method::KnowledgeStream { .. } => RowsOf::Unclassified,
        Method::UnifiedQuery { .. }
        | Method::Uql { .. }
        | Method::ExplainPlan { .. }
        | Method::ExplainProvenance { .. }
        | Method::ExplainProvenanceByIds { .. }
        | Method::ExplainPolicy { .. }
        | Method::RetrievalRound { .. }
        | Method::TxnPlanWriteback { .. }
        | Method::TxnUnifiedQuery { .. }
        | Method::TxnUql { .. }
        | Method::SqlSourceBatch { .. } => RowsOf::Unclassified,
        Method::ExplainBelief { .. }
        | Method::EpistemicStatus { .. }
        | Method::WhatChanged { .. }
        | Method::RecomputeMaterialization { .. }
        | Method::MaterializationStatus { .. }
        | Method::StaleMaterializations
        | Method::ResolveConflict { .. }
        | Method::ExplainEvidence { .. }
        | Method::CausalEstimate { .. }
        | Method::CausalCounterfactual { .. }
        | Method::CausalVerify { .. }
        | Method::JustifyClaim { .. }
        | Method::RankByProvenance { .. }
        | Method::TxnMaterializeBelief { .. } => RowsOf::Unclassified,
        Method::RegisterForeignSource { .. }
        | Method::RegisterGraphView { .. }
        | Method::ListForeignSources { .. }
        | Method::GetForeignSource { .. }
        | Method::ProbeForeignSource { .. }
        | Method::ShareForeignSource { .. }
        | Method::UnshareForeignSource { .. }
        | Method::ForeignSourceDetach { .. }
        | Method::ForeignSourceParity { .. }
        | Method::QueryForeignColumns { .. }
        | Method::ForeignReadOpen { .. }
        | Method::ForeignReadChunk { .. }
        | Method::ForeignReadComplete { .. }
        | Method::ForeignReadAbort { .. } => RowsOf::Unclassified,
        Method::RegisterUdf { .. } | Method::RunUdf { .. } => RowsOf::Unclassified,
        Method::DistributedCompute { .. }
        | Method::CreateMatView { .. }
        | Method::GetMatView { .. }
        | Method::RefreshMatView { .. } => RowsOf::Unclassified,
        Method::PlanMatViewDefine { .. }
        | Method::PlanMatViewGet { .. }
        | Method::PlanMatViewRefresh { .. }
        | Method::PlanMatViewDrop { .. } => RowsOf::Unclassified,
        Method::TxnAxiom { .. }
        | Method::OwlReason { .. }
        | Method::OwlReasonDistributed { .. }
        | Method::OwlExplain { .. } => RowsOf::Unclassified,
        Method::TxnConstruct { .. } | Method::Sparql { .. } => RowsOf::Unclassified,
        Method::BlobBegin { .. }
        | Method::BlobChunkPut { .. }
        | Method::BlobCommit { .. }
        | Method::BlobFetchBegin { .. }
        | Method::BlobChunkGet { .. }
        | Method::BlobFetchEnd { .. }
        | Method::BlobRef { .. }
        | Method::BlobUnref { .. }
        | Method::BlobGc
        | Method::MediaPut { .. }
        | Method::MediaGet { .. }
        | Method::MediaTombstone { .. } => RowsOf::Unclassified,
        Method::KvGet { .. }
        | Method::KvPut { .. }
        | Method::KvDelete { .. }
        | Method::KvScan { .. }
        | Method::KvDeclareNamespace { .. }
        | Method::KvNamespaceDeclaration { .. }
        | Method::KvCas { .. } => RowsOf::Unclassified,
        Method::ImportSqliteFile { .. } | Method::ExportSqliteFile { .. } => RowsOf::Unclassified,
        Method::GetRdf | Method::RunRules { .. } => RowsOf::Unclassified,
        Method::SparqlVirtual { .. } => RowsOf::Unclassified,
        Method::CdcRead { .. }
        | Method::RegisterContinuousQuery { .. }
        | Method::ReadContinuousQuery { .. }
        | Method::DropContinuousQuery { .. }
        | Method::Watch { .. }
        | Method::RegisterTrigger { .. }
        | Method::DropTrigger { .. }
        | Method::ListTriggers { .. }
        | Method::FiredTriggers { .. }
        | Method::CepSubscribe { .. }
        | Method::CepPoll { .. }
        | Method::CepUnsubscribe { .. } => RowsOf::Unclassified,
        Method::MineClassifyFit { .. } | Method::ProcessConformance { .. } => RowsOf::Unclassified,
        Method::GraphLearnPredictNary { .. } => RowsOf::Unclassified,
        Method::MiningPipelineEvaluate { .. } | Method::MiningPipelineCompare { .. } => {
            RowsOf::Unclassified
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(method: &Method) -> MethodRows {
        match method_rows(method).unwrap() {
            RowsOf::Known(rows) => rows,
            other => panic!("{}: {other:?}", method.tag_name()),
        }
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_batch_names_the_rows_of_every_operation() {
        let batch = Method::Batch {
            operations: vec![
                BatchOperation::GetNodeProperties {
                    node_id: "read".into(),
                },
                BatchOperation::CompareAndSetNodeFields {
                    node_id: "changed".into(),
                    conditions_msgpack: Vec::new(),
                    updates_msgpack: Vec::new(),
                },
                BatchOperation::CreateNodeIfAbsent {
                    node_id: "new".into(),
                    properties_msgpack: Vec::new(),
                },
            ],
        };
        let rows = known(&batch);
        assert_eq!(rows.reads, ids([&"changed".to_string(), &"read".into()]));
        assert_eq!(rows.changes, ids([&"changed".to_string()]));
        assert_eq!(rows.creates, ids([&"new".to_string()]));
        assert!(rows.deletes.is_empty() && rows.embeddings.is_empty());
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_batch_with_a_claim_is_not_known_beforehand() {
        let claim = Method::Batch {
            operations: vec![BatchOperation::ClaimNext {
                label: "job".into(),
                updates_msgpack: Vec::new(),
            }],
        };
        assert_eq!(method_rows(&claim).unwrap(), RowsOf::NotKnownBeforehand);
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_batch_update_names_every_row_and_refuses_an_unknown_operation() {
        let encode = |operations: serde_json::Value| Method::BatchUpdate {
            operations_msgpack: rmp_serde::to_vec_named(&operations).unwrap(),
        };
        let rows = known(&encode(serde_json::json!([
            {"op": "upsert_node", "id": "put", "properties": {"a": 1}},
            {"op": "remove_node", "id": "gone"},
            {"op": "add_edge", "source": "from", "target": "to", "properties": {}},
            {"op": "add_embedding", "id": "seen", "embedding": [0.5]},
        ])));
        assert!(rows.changes.contains("put") && rows.creates.contains("put"));
        assert!(rows.deletes.contains("gone") && rows.embeddings.contains("seen"));
        assert_eq!(rows.reads, ids([&"from".to_string(), &"to".into()]));
        assert!(method_rows(&encode(serde_json::json!([{"op": "swap", "id": "x"}]))).is_err());
        assert!(method_rows(&encode(serde_json::json!([{"op": "remove_node"}]))).is_err());
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_memory_row_moves_a_counter() {
        let remove = |id: &str| Method::RemoveNode { node_id: id.into() };
        assert!(known(&remove("memory:t:1")).moves_a_counter());
        assert!(!known(&remove("note:1")).moves_a_counter());
    }
}
