//! The graph rows a method names: which it reads, changes, deletes and creates.
//!
//! This is the one list. The row rule of a write, the commit of a small write and the row rule of
//! a read all take the rows from here. Every variant has an entry: a new method does not compile
//! without one.

use std::collections::BTreeSet;

use medulla_query_types::wire::BatchOperation;
use serde_json::Value;

use super::Method;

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
        match Method::from(operation).rows()? {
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

impl Method {
    /// The rows this method names. An `Err` is a payload that does not decode.
    pub fn rows(&self) -> Result<RowsOf, String> {
        Ok(match self {
            Self::GetNodeProperties { node_id } => reads([node_id]),
            Self::AddNode { node_id, .. } => RowsOf::Known(puts(node_id)),
            Self::CreateNodeIfAbsent { node_id, .. } => RowsOf::Known(MethodRows {
                creates: ids([node_id]),
                ..MethodRows::default()
            }),
            Self::RemoveNode { node_id } => RowsOf::Known(MethodRows {
                deletes: ids([node_id]),
                ..MethodRows::default()
            }),
            Self::CompareAndSetNodeFields { node_id, .. }
            | Self::Reinforce { node_id, .. }
            | Self::DecayNode { node_id, .. }
            | Self::SetPose { node_id, .. } => changes([node_id]),
            Self::DecayMemories { ids, .. } => changes(ids),
            Self::TouchNodes { node_ids } => changes(node_ids),
            Self::AddEmbedding { node_id, .. } => RowsOf::Known(MethodRows {
                embeddings: ids([node_id]),
                ..MethodRows::default()
            }),
            Self::AddEdge {
                source_id,
                target_id,
                ..
            }
            | Self::RemoveEdge {
                source_id,
                target_id,
                ..
            }
            | Self::InvalidateEdge {
                source_id,
                target_id,
                ..
            } => reads([source_id, target_id]),
            Self::SupersedeEdge {
                source_id,
                target_id,
                prior_source,
                prior_target,
                ..
            } => reads([source_id, target_id, prior_source, prior_target]),
            Self::Batch { operations } => batch_rows(operations)?,
            Self::BatchUpdate { operations_msgpack } => batch_update_rows(operations_msgpack)?,
            // They write no row.
            Self::ClearLedger | Self::DeclareEmbeddingSpace { .. } => {
                RowsOf::Known(MethodRows::default())
            }
            Self::ClaimNext { .. }
            | Self::CreateSummaryNode { .. }
            | Self::Consolidate { .. }
            | Self::EvictBelow { .. }
            | Self::Maintain { .. }
            | Self::AddSceneObject { .. }
            | Self::Reparent { .. }
            | Self::StartTrajectory { .. }
            | Self::AppendStep { .. }
            | Self::ClearGraph
            | Self::DecaySweep { .. }
            | Self::PruneByLifecycle { .. }
            | Self::CompactNodesByType { .. }
            | Self::FromMsgpack { .. }
            | Self::Reconcile { .. }
            | Self::ApplyMutation { .. }
            | Self::ApplyLedger { .. }
            | Self::RunDatalogReasoning { .. }
            | Self::RunTemporalRules { .. }
            | Self::Sql { .. }
            | Self::CypherQuery { .. }
            | Self::LiveArtifactPut { .. }
            | Self::LiveArtifactRefresh { .. }
            | Self::StoredQueryPut { .. }
            | Self::StoredQueryRetire { .. }
            | Self::StoredQueryCall { .. }
            | Self::ApproveEntityLink { .. }
            | Self::EncodeDocument { .. } => RowsOf::NotKnownBeforehand,
            #[cfg(feature = "rdf")]
            Self::AddTriples { .. } | Self::RemoveTriples { .. } | Self::DropNamedGraph => {
                RowsOf::NotKnownBeforehand
            }
            #[cfg(feature = "graphql")]
            Self::GraphQl { .. } => RowsOf::NotKnownBeforehand,
            #[cfg(feature = "graphlearn")]
            Self::GraphLearnFit { .. } | Self::GraphLearnPredict { .. } => {
                RowsOf::NotKnownBeforehand
            }
            #[cfg(feature = "mining")]
            Self::MineAnomaly { .. }
            | Self::MineAssociate { .. }
            | Self::MineCausalImpact { .. }
            | Self::MineClassifyPredict { .. }
            | Self::MineCluster { .. }
            | Self::MineCommunity { .. }
            | Self::MineEntityResolve { .. }
            | Self::MineForecast { .. }
            | Self::MineOntologyGap { .. }
            | Self::MineProcess { .. }
            | Self::MineReduce { .. }
            | Self::MineRetrievalQuality { .. }
            | Self::MineRiskPropagation { .. }
            | Self::MineRootCause { .. }
            | Self::MineSequence { .. }
            | Self::MineSubgraph { .. }
            | Self::MineText { .. } => RowsOf::NotKnownBeforehand,
            #[cfg(feature = "ml-pipeline")]
            Self::MiningPipelinePredict { .. }
            | Self::MiningPipelineServe { .. }
            | Self::MiningPipelineTrain { .. } => RowsOf::NotKnownBeforehand,
            Self::ArchitectureModelImport { .. }
            | Self::ArgumentMapPut { .. }
            | Self::AssistantProfile { .. }
            | Self::BusHeartbeat { .. }
            | Self::BusRegister { .. }
            | Self::DomainPack { .. }
            | Self::GraphSchema { .. }
            | Self::HarnessEdit { .. }
            | Self::IcvConfigure { .. }
            | Self::IndexHarnessSessionBatch { .. }
            | Self::MemoryRemember { .. }
            | Self::NlQueryCorrect { .. }
            | Self::ObservationState { .. }
            | Self::Participant { .. }
            | Self::PolicySourceBind { .. }
            | Self::ProcessCompile { .. }
            | Self::ProcessDocumentImport { .. }
            | Self::ProcessModelDeploy { .. }
            | Self::ProcessModelImport { .. }
            | Self::RetentionCleanupRun { .. }
            | Self::RetrievalFeedbackRecord { .. }
            | Self::SchemaProjections { .. }
            | Self::SourceSync { .. }
            | Self::SyncMemorySnapshotStore { .. }
            | Self::WorkflowRegistry { .. } => RowsOf::EngineRecords,
            #[cfg(feature = "broker")]
            Self::BindQueue { .. }
            | Self::BrokerAck { .. }
            | Self::BrokerAckTag { .. }
            | Self::BrokerConsume { .. }
            | Self::BrokerNackTag { .. }
            | Self::BrokerReject { .. }
            | Self::BrokerRenewTag { .. }
            | Self::DeclareExchange { .. }
            | Self::DeclareQueue { .. }
            | Self::DeleteExchange { .. }
            | Self::Publish { .. }
            | Self::PublishConfirmed { .. }
            | Self::PublishEx { .. }
            | Self::PublishIdempotent { .. }
            | Self::StreamCommitOffset { .. }
            | Self::StreamDeclare { .. }
            | Self::StreamPublish { .. }
            | Self::StreamTrim { .. }
            | Self::SweepExpired { .. }
            | Self::UnbindQueue { .. } => RowsOf::EngineRecords,
            #[cfg(feature = "finance")]
            Self::FinanceAlertRaise { .. }
            | Self::FinanceFactorRecord { .. }
            | Self::FinanceOrderPromote { .. }
            | Self::FinanceOrderStage { .. }
            | Self::FinanceReceiptTransition { .. }
            | Self::FinanceRecordPut { .. } => RowsOf::EngineRecords,
            #[cfg(feature = "modality-serving")]
            Self::ServedModality { .. } => RowsOf::EngineRecords,
            Self::HasNode { .. }
            | Self::GetNodes
            | Self::GetNodesByLabel { .. }
            | Self::ClaimWorkItem { .. }
            | Self::AcquireCapacity { .. }
            | Self::RenewCapacity { .. }
            | Self::ReleaseCapacity { .. }
            | Self::StartCapacity { .. }
            | Self::RevokeCapacity { .. }
            | Self::ReclaimExpiredCapacity { .. }
            | Self::ReconcileCapacity { .. }
            | Self::CapacityStatus { .. }
            | Self::UpdateCapacityCell { .. }
            | Self::ThrottleCapacityCell { .. }
            | Self::SubmitWorkItem { .. }
            | Self::AgentLibrary { .. }
            | Self::AgentGraph { .. }
            | Self::AgentComponent { .. }
            | Self::AgentTemplate { .. }
            | Self::SemanticIndex { .. }
            | Self::KgDelegate { .. }
            | Self::SubmitWorkItems { .. }
            | Self::MintWorkItemClaimCapability { .. }
            | Self::VerifyWorkItemClaimCapability { .. }
            | Self::RenewWorkItemLease { .. }
            | Self::CommitWorkItemResult { .. }
            | Self::CancelWorkItem { .. }
            | Self::DeferWorkItem { .. }
            | Self::CasWorkItemMetadata { .. }
            | Self::ReserveWorkItemResources { .. }
            | Self::ReleaseWorkItemResources { .. }
            | Self::ReclaimWorkItemResources { .. }
            | Self::QueryWorkItemReservation { .. }
            | Self::ResourceReservationStatus { .. }
            | Self::UpdateResourceHost { .. }
            | Self::ReserveDevelopmentLane { .. }
            | Self::RenewDevelopmentLane { .. }
            | Self::ObserveDevelopmentLane { .. }
            | Self::FinishDevelopmentLane { .. }
            | Self::CleanupDevelopmentLane { .. }
            | Self::QueryDevelopmentLane { .. }
            | Self::DevelopmentLaneStatus { .. }
            | Self::UpdateDevelopmentLaneQuota { .. }
            | Self::SummaryChildren { .. }
            | Self::SummariesAtLevel { .. }
            | Self::WorldTransform { .. }
            | Self::SceneChildren { .. }
            | Self::DiscountedReturn { .. }
            | Self::BestTrajectory { .. }
            | Self::GetNodePropertiesBatch { .. }
            | Self::HasNodesBatch { .. }
            | Self::NodeCount
            | Self::NodeCountBySource
            | Self::NodeIds
            | Self::HasEdge { .. }
            | Self::GetEdges
            | Self::GetEdgesPage { .. }
            | Self::GetEdgeProperties { .. }
            | Self::GetEdgePropertiesBatch { .. }
            | Self::EdgeCount
            | Self::InDegree { .. }
            | Self::OutDegree { .. }
            | Self::GetPredecessors { .. }
            | Self::GetSuccessors { .. }
            | Self::GetNeighbors { .. }
            | Self::GetNeighborsBatch { .. }
            | Self::UnionGetNodeProperties { .. }
            | Self::UnionGetNodesByLabel { .. }
            | Self::UnionGetNeighbors { .. }
            | Self::TopologicalSort
            | Self::FindCycle
            | Self::GetShortestPath { .. }
            | Self::GetBlastRadius { .. }
            | Self::DegreeCentrality { .. }
            | Self::DegreeCentralityAll
            | Self::BetweennessCentrality
            | Self::PageRank { .. }
            | Self::PersonalizedPageRank { .. }
            | Self::ConnectedComponents
            | Self::StronglyConnectedComponents
            | Self::MinimumSpanningTree
            | Self::CommunityDetection { .. }
            | Self::CommunityDetectEphemeral { .. }
            | Self::MineTopology { .. }
            | Self::GraphColoring
            | Self::ComputeSimilarityEdges { .. }
            | Self::ResolveCandidates { .. }
            | Self::ClusterHierarchyRefresh { .. }
            | Self::ClusterHierarchyClusters { .. }
            | Self::ClusterHierarchyExpand { .. }
            | Self::GetContextView { .. }
            | Self::MultiGraphBatchUpdate { .. }
            | Self::Metrics
            | Self::EvictLRU { .. }
            | Self::ToMsgpack
            | Self::GetLedger
            | Self::GetSubgraph { .. }
            | Self::GetNeighborhood { .. }
            | Self::Fork
            | Self::DiffAgainst { .. }
            | Self::ApplyChangeEnvelope { .. }
            | Self::ApplyChangeEnvelopes { .. }
            | Self::ApplyChangeEnvelopeDraft { .. }
            | Self::ApplyChangeEnvelopeDrafts { .. }
            | Self::GetChangeEnvelope { .. }
            | Self::GetContentVersion { .. }
            | Self::GetChangeCursor { .. }
            | Self::CreateGraph { .. }
            | Self::DeleteGraph { .. }
            | Self::ListGraphs
            | Self::Reshard { .. }
            | Self::CatalogAssign { .. }
            | Self::CatalogReassign { .. }
            | Self::CatalogRemove { .. }
            | Self::CatalogList
            | Self::RebalancePlan { .. }
            | Self::RebalanceExecute { .. }
            | Self::RaftAddLearner { .. }
            | Self::RaftChangeMembership { .. }
            | Self::ClusterMembers
            | Self::RegisterServer { .. }
            | Self::ListRegisteredServers { .. }
            | Self::FleetCatalog { .. }
            | Self::PlacementRoute { .. }
            | Self::PlacementAdmin { .. }
            | Self::Backup { .. }
            | Self::Restore { .. }
            | Self::ReleaseHold { .. }
            | Self::CreateChannel { .. }
            | Self::JoinChannel { .. }
            | Self::LeaveChannel { .. }
            | Self::CloseChannel { .. }
            | Self::SendMessage { .. }
            | Self::GetChannelMessages { .. }
            | Self::ListChannels
            | Self::GetChannelMembers { .. }
            | Self::Ping
            | Self::EngineCapabilities
            | Self::Health
            | Self::IngestWorkerStatus
            | Self::Shutdown
            | Self::CancelRequest { .. }
            | Self::Vf2SubgraphMatch { .. }
            | Self::ParseFile { .. }
            | Self::ParseFiles { .. }
            | Self::IndexRepository { .. }
            | Self::ObserveScreen { .. }
            | Self::SemanticSearch { .. }
            | Self::Discover { .. }
            | Self::RetrievalContextSearch { .. }
            | Self::IndexlessRetrieve { .. }
            | Self::SynthesizeSearchTask { .. }
            | Self::MatchOntologyTerms { .. }
            | Self::BatchL2Normalize { .. }
            | Self::FinanceOptimizePortfolio { .. }
            | Self::FinanceRiskParity { .. }
            | Self::FinanceBlackLitterman { .. }
            | Self::FinanceEfficientFrontier { .. }
            | Self::DsLinearRegression { .. }
            | Self::DsKMeans { .. }
            | Self::DsPca { .. }
            | Self::DsComputeStats { .. }
            | Self::DsTrainTestSplit { .. }
            | Self::DsSoftmax { .. }
            | Self::DsLogSoftmax { .. }
            | Self::DsCrossEntropy { .. }
            | Self::DsDpoLoss { .. }
            | Self::DsGrpoSurrogate { .. }
            | Self::DsKlDivergence { .. }
            | Self::DsAdamStep { .. }
            | Self::DsSgdStep { .. }
            | Self::FinanceVar { .. }
            | Self::FinanceCvar { .. }
            | Self::FinanceMaxDrawdown { .. }
            | Self::FinanceDrawdownSeries { .. }
            | Self::FinanceDownsideDeviation { .. }
            | Self::FinanceRiskMetrics { .. }
            | Self::FinanceMonteCarloVar { .. }
            | Self::FinanceStressTest { .. }
            | Self::FinanceSignalDecay { .. }
            | Self::FinanceCombineAlphas { .. }
            | Self::FinanceCrossSectionalRank { .. }
            | Self::FinanceMomentum { .. }
            | Self::FinanceMeanReversion { .. }
            | Self::FinanceTwap { .. }
            | Self::FinanceVwap { .. }
            | Self::FinanceMarketImpact { .. }
            | Self::FinancePairsTrading { .. }
            | Self::FinanceAvellanedaStoikov { .. }
            | Self::FinanceGltQuotes { .. }
            | Self::FinanceLogitQuotes { .. }
            | Self::FinanceGlostenMilgromSpread { .. }
            | Self::FinanceExpectedPnlRate { .. }
            | Self::FinanceBreakevenAlpha { .. }
            | Self::FinanceOfiSeries { .. }
            | Self::FinanceMicropriceSeries { .. }
            | Self::FinanceVpinPm { .. }
            | Self::FinanceHawkesMle { .. }
            | Self::FinanceHardimanBouchaud { .. }
            | Self::FinanceKyleLambda { .. }
            | Self::FinanceSurveillanceRisk { .. }
            | Self::FinanceKellyFraction { .. }
            | Self::FinancePositionSize { .. }
            | Self::FinanceDistributionShift { .. }
            | Self::FinancePatternClassify { .. }
            | Self::FinanceAmlScreen { .. }
            | Self::FinanceCapitalRatios { .. }
            | Self::FinanceExpectedLoss { .. }
            | Self::FinanceSettlementChain { .. }
            | Self::FinanceRegimeChain { .. }
            | Self::FinanceExecutionSchedule { .. }
            | Self::FinanceMarketMakingQuote { .. }
            | Self::FinancePairsSignal { .. }
            | Self::FinanceFactorRank { .. }
            | Self::WalletKeyTrustGet { .. }
            | Self::FinanceBayesianKelly { .. }
            | Self::FinancePosteriorCredibleInterval { .. }
            | Self::FinanceMarkovTransitionMatrix { .. }
            | Self::FinanceOrderBookImbalance { .. }
            | Self::FinanceQueueImbalance { .. }
            | Self::FinanceRealizedVolTick { .. }
            | Self::FinanceSpreadReversion { .. }
            | Self::FinanceAlphaCombinationEngine { .. }
            | Self::FinanceConvergenceGate { .. }
            | Self::FinanceEmpiricalKelly { .. }
            | Self::FinanceSabrImpliedVol { .. }
            | Self::FinanceSabrSmile { .. }
            | Self::FinanceSabrCalibrate { .. }
            | Self::RegisterIdentity { .. }
            | Self::GetIdentity { .. }
            | Self::GraphOwnershipPlan { .. }
            | Self::GetDelegationRecord { .. }
            | Self::CheckAccess { .. }
            | Self::CheckResourceAccess { .. }
            | Self::RbacAdmin { .. }
            | Self::RbacElevation { .. }
            | Self::GovernedChange { .. }
            | Self::Identity { .. }
            | Self::ApplyMultisigMutation { .. }
            | Self::NlQuery { .. }
            | Self::NlQueryExplain { .. }
            | Self::NlQueryPlan { .. }
            | Self::ApproveSourceQuery { .. }
            | Self::VerifySourceQueryApproval { .. }
            | Self::StoredQueryGet { .. }
            | Self::StoredQueryList { .. }
            | Self::ContextCompile { .. }
            | Self::ViewportQuery { .. }
            | Self::ResolveViewportSelection { .. }
            | Self::CorpusRetrieve { .. }
            | Self::CodeContext { .. }
            | Self::CodeNavigation { .. }
            | Self::CodeHealthSweep { .. }
            | Self::Diagnose { .. }
            | Self::EncodedDocumentSearch { .. }
            | Self::ProjectionRead { .. }
            | Self::BeginTxn { .. }
            | Self::TxnAddNode { .. }
            | Self::TxnRemoveNode { .. }
            | Self::TxnAddEdge { .. }
            | Self::TxnRemoveEdge { .. }
            | Self::TxnCas { .. }
            | Self::TxnAddEmbedding { .. }
            | Self::TxnBlobRef { .. }
            | Self::TxnAddMeasurement { .. }
            | Self::Commit { .. }
            | Self::Rollback { .. }
            | Self::TsAppend { .. }
            | Self::TsRange { .. }
            | Self::TsAsofJoin { .. }
            | Self::TsWindow { .. }
            | Self::TsGapFill { .. }
            | Self::TsEvict { .. }
            | Self::TsDeleteSeries { .. }
            | Self::TsListSeries
            | Self::TsDefineSeries { .. }
            | Self::TsDefineStateSpace { .. }
            | Self::ShaclValidate { .. }
            | Self::RdfStageChunk { .. }
            | Self::RdfStageCommit { .. }
            | Self::OntologyInspect { .. }
            | Self::OntologyCanonicalHash { .. }
            | Self::IcvViolations { .. }
            | Self::ShexValidate { .. }
            | Self::LiveArtifactGet { .. }
            | Self::ArgumentMapGet { .. }
            | Self::ArgumentMapEvaluate { .. }
            | Self::AgentAssemble { .. }
            | Self::CapabilityCoverage { .. }
            | Self::AgentExecutionAnswer { .. }
            | Self::RevisionProposalList { .. }
            | Self::GuardrailEntailment { .. }
            | Self::DecisionCommit { .. }
            | Self::Decide { .. }
            | Self::DecisionFit { .. }
            | Self::DecisionEval { .. }
            | Self::DecisionLog { .. }
            | Self::CorrectionRecord { .. }
            | Self::KnowledgeFlag { .. }
            | Self::KnowledgeCuration { .. }
            | Self::FrictionReport { .. }
            | Self::SkillTelemetry { .. }
            | Self::FailureIngest { .. }
            | Self::Usage { .. }
            | Self::FeatureLedger { .. }
            | Self::Claims { .. }
            | Self::Loops { .. }
            | Self::BeliefRevise { .. }
            | Self::PublishSkillPackage { .. }
            | Self::Solve { .. }
            | Self::ConnectorPack { .. }
            | Self::ArchitectureView { .. }
            | Self::ArchitectureModelExport { .. }
            | Self::ProcessDocumentExport { .. }
            | Self::ProcessModelExport { .. }
            | Self::SourceIngest { .. }
            | Self::SourceIngestStatus { .. }
            | Self::MeasureIngestThroughput { .. }
            | Self::VerifyIngestReadback { .. }
            | Self::WriteBack { .. }
            | Self::ConceptLineage { .. }
            | Self::GraphSchemaList
            | Self::GraphSchemaGet { .. }
            | Self::GraphSchemaClasses { .. }
            | Self::MutationOutbox { .. }
            | Self::EdgeIndex { .. }
            | Self::EdgeSearch { .. }
            | Self::ColumnLineage { .. }
            | Self::CrossSourceQuestion { .. }
            | Self::SupplyChainImpact { .. }
            | Self::CatalogUsage { .. }
            | Self::CatalogRead { .. }
            | Self::RecordRelease { .. }
            | Self::RecordGateVerdict { .. }
            | Self::FileDefect { .. }
            | Self::TransitionDefect { .. }
            | Self::GetDefect { .. }
            | Self::LandingPolicyPut { .. }
            | Self::RecordDeployment { .. }
            | Self::DeployRecordPut { .. }
            | Self::DeployRecordGet { .. }
            | Self::DeployRecordList { .. }
            | Self::ApprovalGateResolve { .. }
            | Self::GoalList { .. }
            | Self::GoalIterations { .. }
            | Self::GoalControl { .. }
            | Self::ConnectorRuns { .. }
            | Self::ConnectorRunRecord { .. }
            | Self::ConnectorRunGet { .. }
            | Self::SourceConnectionGet { .. }
            | Self::SourceConnectionList { .. }
            | Self::SourceConnectionControl { .. }
            | Self::SourceMappingGet { .. }
            | Self::SourceMappingControl { .. }
            | Self::GoalPut { .. }
            | Self::ProposalPut { .. }
            | Self::ProposalList { .. }
            | Self::SpecQuestion { .. }
            | Self::LifecycleTrace { .. }
            | Self::DeliveryOpen { .. }
            | Self::DeliveryFeedback { .. }
            | Self::DeliveryReport { .. }
            | Self::DeliveryStatus { .. }
            | Self::DeliveryList { .. }
            | Self::DeliveryStop { .. }
            | Self::DeliveryRetry { .. }
            | Self::DeliveryRespond { .. }
            | Self::TriageDefect { .. }
            | Self::SchemaDriftList { .. }
            | Self::SchemaDriftGet { .. }
            | Self::SchemaRepairPropose { .. }
            | Self::SchemaRepairApprove { .. }
            | Self::SpecStatus { .. }
            | Self::ProposalDecide { .. }
            | Self::ProjectModeSet { .. }
            | Self::ProjectModeGet { .. }
            | Self::ConfigLayers { .. }
            | Self::SourceCoverage { .. }
            | Self::GitExportPack { .. }
            | Self::GitRefsList { .. }
            | Self::ParticipantRead { .. }
            | Self::PublishRunCheckpoint { .. }
            | Self::GetRunCheckpoint { .. }
            | Self::PublishCurrentPlan { .. }
            | Self::GetCurrentPlan { .. }
            | Self::GetSessionUsage { .. }
            | Self::GetShardWriterWidth { .. }
            | Self::GetRunWorkItem { .. }
            | Self::GetWorkItem { .. }
            | Self::ListWorkItemTransitions { .. }
            | Self::MarkWorkItemEffectStarted { .. }
            | Self::RecordEffectReceipt { .. }
            | Self::SubmitAdmittedRequest { .. }
            | Self::GetEffectReceipt { .. }
            | Self::GetAdmittedRequest { .. }
            | Self::TraceCritique { .. }
            | Self::ListWorkItems { .. }
            | Self::GetWorkItemOutcome { .. }
            | Self::IssueHostStartGrant { .. }
            | Self::IssueControlLease { .. }
            | Self::TransitionControlLease { .. }
            | Self::GetControlLease { .. }
            | Self::FreshnessFeed { .. }
            | Self::PolicyEvolution { .. }
            | Self::PolicyEvolutionStore { .. }
            | Self::ListControlLeases { .. }
            | Self::GapUpsert { .. }
            | Self::GapTransition { .. }
            | Self::GapSettle { .. }
            | Self::WorkOfferPut { .. }
            | Self::GapGet { .. }
            | Self::GapList { .. }
            | Self::TelemetryDerive { .. }
            | Self::GetTelemetrySnapshot { .. }
            | Self::StandardsDrift { .. }
            | Self::RunTraceExport { .. }
            | Self::RunMetrics { .. }
            | Self::UsageLiveLimits
            | Self::NodeBody { .. }
            | Self::IncidentRecordAnomaly { .. }
            | Self::IncidentCorrelate { .. }
            | Self::IncidentEvidence { .. }
            | Self::IncidentRelatedClaims { .. }
            | Self::IncidentSetStatus { .. }
            | Self::QualityRulePut { .. }
            | Self::ClassificationClaim { .. }
            | Self::Glossary { .. }
            | Self::CredentialReceipt { .. }
            | Self::Stewardship { .. }
            | Self::DashboardAsset { .. }
            | Self::ActionRegister { .. }
            | Self::ActionSubmit { .. }
            | Self::ActionList { .. }
            | Self::LineageIngest { .. }
            | Self::NumericEvaluate { .. }
            | Self::RetireSealedRecord { .. }
            | Self::EnrichDocument { .. }
            | Self::BundleExport { .. }
            | Self::BundleImport { .. }
            | Self::SemanticEnrich { .. }
            | Self::SelectWebPages { .. }
            | Self::CreateBranch { .. }
            | Self::BranchWrite { .. }
            | Self::BranchDiff { .. }
            | Self::BranchMerge { .. }
            | Self::BranchReadAt { .. }
            | Self::SubmitChangeset { .. }
            | Self::RevertChangeset { .. }
            | Self::SubmitSymbolEdit { .. }
            | Self::ImportGitHistory { .. }
            | Self::IngestEnqueue { .. }
            | Self::IngestQueueDepth { .. }
            | Self::ReadTree { .. }
            | Self::SetPathGrant { .. }
            | Self::ListPathGrants { .. }
            | Self::ReadPathHistory { .. }
            | Self::ReadBlame { .. }
            | Self::BisectStep { .. }
            | Self::ContextFacts { .. }
            | Self::ReadSpan { .. }
            | Self::AtomContext { .. }
            | Self::OpenGraphSnapshot
            | Self::GraphLiveLimits
            | Self::ReadGraphChanges { .. }
            | Self::BusRoster { .. }
            | Self::MeetingTranscriptRevision { .. }
            | Self::MeetingSummaryContext { .. }
            | Self::MeetingSummaryCommit { .. }
            | Self::MeetingTranscriptRead { .. }
            | Self::MeetingSummaryGet { .. }
            | Self::DocumentDelete { .. }
            | Self::DataPrepDeclare { .. }
            | Self::DataPrepDeclarationRead { .. }
            | Self::TranscriptRead { .. }
            | Self::OntologySlice { .. }
            | Self::OntologySample { .. }
            | Self::ProposalRevise { .. }
            | Self::CompetencyCheck { .. }
            | Self::ExplainFact { .. }
            | Self::QuarantineRead { .. }
            | Self::ReadMemorySnapshot { .. }
            | Self::ListMemorySnapshots { .. }
            | Self::SyncMemorySnapshot { .. }
            | Self::MemoryRecall { .. }
            | Self::MemoryExport { .. }
            | Self::DataProductRegister { .. }
            | Self::AccessRequestOpen { .. }
            | Self::AccessRequestDecide { .. }
            | Self::DescribeContract { .. }
            | Self::Introspect { .. }
            | Self::Profile { .. }
            | Self::TaskQueueEnqueue { .. }
            | Self::TaskQueueClaim { .. }
            | Self::TaskQueueRenew { .. }
            | Self::TaskQueueAck { .. }
            | Self::StartSourceDrain { .. }
            | Self::SourceDrainStatus { .. }
            | Self::DeadLetterList { .. }
            | Self::DeadLetterRedrive { .. }
            | Self::GetSchedulerConfig
            | Self::WorkerRegister { .. }
            | Self::WorkerHeartbeat { .. }
            | Self::AdmitWorkerTask { .. }
            | Self::DowntimeSelections { .. }
            | Self::SetSchedulerConfig { .. }
            | Self::SchemaContext { .. }
            | Self::AwaitWatermark { .. }
            | Self::PutObservation { .. }
            | Self::BookmarkSemanticSearch { .. }
            | Self::CodeExplanationRead { .. }
            | Self::CodeExplanationNotes { .. }
            | Self::DesignSkillSequenceRead { .. }
            | Self::DesignArtifactRead { .. }
            | Self::BookmarkRelations { .. } => RowsOf::Unclassified,
            #[cfg(feature = "broker")]
            Self::StreamRead { .. } | Self::StreamCommittedOffset { .. } => RowsOf::Unclassified,
            #[cfg(feature = "security")]
            Self::AuditVerify
            | Self::AuditAppend { .. }
            | Self::AuditReadEvent { .. }
            | Self::AuditList { .. }
            | Self::ObserverAppend { .. }
            | Self::ObserverList { .. }
            | Self::AuditProveInclusion { .. } => RowsOf::Unclassified,
            #[cfg(feature = "cost")]
            Self::ResourceStatsPage { .. } => RowsOf::Unclassified,
            #[cfg(feature = "datascience")]
            Self::DsFitEstimator { .. } | Self::DsPredictEstimator { .. } => RowsOf::Unclassified,
            #[cfg(feature = "finance")]
            Self::FinanceMatchOrders { .. }
            | Self::FinanceProfitAttribution { .. }
            | Self::FinanceForensicReport { .. }
            | Self::FinanceRecordGet { .. }
            | Self::FinanceReceiptList { .. }
            | Self::FinanceAccountProject { .. }
            | Self::FinancePerformance { .. }
            | Self::RegimeForecast { .. }
            | Self::RegimeSizingInput { .. }
            | Self::FinanceOrderReceiptGet { .. }
            | Self::FinanceOrderLimitCheck { .. }
            | Self::FinanceMarket { .. }
            | Self::FinanceSignalModels { .. } => RowsOf::Unclassified,
            #[cfg(feature = "jobs")]
            Self::AnalyticsJob { .. } => RowsOf::Unclassified,
            #[cfg(feature = "statechart")]
            Self::Statechart { .. } => RowsOf::Unclassified,
            #[cfg(feature = "quantum")]
            Self::Quantum { .. } => RowsOf::Unclassified,
            #[cfg(feature = "asr-native")]
            Self::Asr { .. } => RowsOf::Unclassified,
            #[cfg(feature = "viz")]
            Self::Viz { .. } => RowsOf::Unclassified,
            #[cfg(feature = "knowledge-batch")]
            Self::KnowledgeStream { .. } => RowsOf::Unclassified,
            #[cfg(feature = "query")]
            Self::UnifiedQuery { .. }
            | Self::Uql { .. }
            | Self::ExplainPlan { .. }
            | Self::ExplainProvenance { .. }
            | Self::ExplainProvenanceByIds { .. }
            | Self::ExplainPolicy { .. }
            | Self::RetrievalRound { .. }
            | Self::TxnPlanWriteback { .. }
            | Self::TxnUnifiedQuery { .. }
            | Self::TxnUql { .. }
            | Self::SqlSourceBatch { .. } => RowsOf::Unclassified,
            #[cfg(feature = "epistemic")]
            Self::ExplainBelief { .. }
            | Self::EpistemicStatus { .. }
            | Self::WhatChanged { .. }
            | Self::RecomputeMaterialization { .. }
            | Self::MaterializationStatus { .. }
            | Self::StaleMaterializations
            | Self::ResolveConflict { .. }
            | Self::ExplainEvidence { .. }
            | Self::CausalEstimate { .. }
            | Self::CausalCounterfactual { .. }
            | Self::CausalVerify { .. }
            | Self::JustifyClaim { .. }
            | Self::RankByProvenance { .. }
            | Self::TxnMaterializeBelief { .. } => RowsOf::Unclassified,
            #[cfg(feature = "federation")]
            Self::RegisterForeignSource { .. }
            | Self::RegisterGraphView { .. }
            | Self::ListForeignSources { .. }
            | Self::GetForeignSource { .. }
            | Self::ProbeForeignSource { .. }
            | Self::ShareForeignSource { .. }
            | Self::UnshareForeignSource { .. }
            | Self::ForeignSourceDetach { .. }
            | Self::ForeignSourceParity { .. }
            | Self::QueryForeignColumns { .. }
            | Self::ForeignReadOpen { .. }
            | Self::ForeignReadChunk { .. }
            | Self::ForeignReadComplete { .. }
            | Self::ForeignReadAbort { .. } => RowsOf::Unclassified,
            #[cfg(feature = "wasm-udf")]
            Self::RegisterUdf { .. } | Self::RunUdf { .. } => RowsOf::Unclassified,
            #[cfg(feature = "compute-dist")]
            Self::DistributedCompute { .. }
            | Self::CreateMatView { .. }
            | Self::GetMatView { .. }
            | Self::RefreshMatView { .. } => RowsOf::Unclassified,
            #[cfg(feature = "matview")]
            Self::PlanMatViewDefine { .. }
            | Self::PlanMatViewGet { .. }
            | Self::PlanMatViewRefresh { .. }
            | Self::PlanMatViewDrop { .. } => RowsOf::Unclassified,
            #[cfg(feature = "owl")]
            Self::TxnAxiom { .. }
            | Self::OwlReason { .. }
            | Self::OwlReasonDistributed { .. }
            | Self::OwlExplain { .. } => RowsOf::Unclassified,
            #[cfg(feature = "sparql")]
            Self::TxnConstruct { .. } | Self::Sparql { .. } => RowsOf::Unclassified,
            #[cfg(feature = "blob")]
            Self::BlobBegin { .. }
            | Self::BlobChunkPut { .. }
            | Self::BlobCommit { .. }
            | Self::BlobFetchBegin { .. }
            | Self::BlobChunkGet { .. }
            | Self::BlobFetchEnd { .. }
            | Self::BlobRef { .. }
            | Self::BlobUnref { .. }
            | Self::BlobGc
            | Self::MediaPut { .. }
            | Self::MediaGet { .. }
            | Self::MediaTombstone { .. } => RowsOf::Unclassified,
            #[cfg(feature = "kv")]
            Self::KvGet { .. }
            | Self::KvPut { .. }
            | Self::KvDelete { .. }
            | Self::KvScan { .. }
            | Self::KvDeclareNamespace { .. }
            | Self::KvNamespaceDeclaration { .. }
            | Self::KvCas { .. } => RowsOf::Unclassified,
            #[cfg(feature = "sqlite-file")]
            Self::ImportSqliteFile { .. } | Self::ExportSqliteFile { .. } => RowsOf::Unclassified,
            #[cfg(feature = "rdf")]
            Self::GetRdf | Self::RunRules { .. } => RowsOf::Unclassified,
            #[cfg(feature = "obda")]
            Self::SparqlVirtual { .. } => RowsOf::Unclassified,
            #[cfg(feature = "streaming")]
            Self::CdcRead { .. }
            | Self::RegisterContinuousQuery { .. }
            | Self::ReadContinuousQuery { .. }
            | Self::DropContinuousQuery { .. }
            | Self::Watch { .. }
            | Self::RegisterTrigger { .. }
            | Self::DropTrigger { .. }
            | Self::ListTriggers { .. }
            | Self::FiredTriggers { .. }
            | Self::CepSubscribe { .. }
            | Self::CepPoll { .. }
            | Self::CepUnsubscribe { .. } => RowsOf::Unclassified,
            #[cfg(feature = "mining")]
            Self::MineClassifyFit { .. } | Self::ProcessConformance { .. } => RowsOf::Unclassified,
            #[cfg(feature = "graphlearn")]
            Self::GraphLearnPredictNary { .. } => RowsOf::Unclassified,
            #[cfg(feature = "ml-pipeline")]
            Self::MiningPipelineEvaluate { .. } | Self::MiningPipelineCompare { .. } => {
                RowsOf::Unclassified
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(method: &Method) -> MethodRows {
        match method.rows().unwrap() {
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
        assert_eq!(claim.rows().unwrap(), RowsOf::NotKnownBeforehand);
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
        assert!(encode(serde_json::json!([{"op": "swap", "id": "x"}]))
            .rows()
            .is_err());
        assert!(encode(serde_json::json!([{"op": "remove_node"}]))
            .rows()
            .is_err());
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_memory_row_moves_a_counter() {
        let remove = |id: &str| Method::RemoveNode { node_id: id.into() };
        assert!(known(&remove("memory:t:1")).moves_a_counter());
        assert!(!known(&remove("note:1")).moves_a_counter());
    }
}
