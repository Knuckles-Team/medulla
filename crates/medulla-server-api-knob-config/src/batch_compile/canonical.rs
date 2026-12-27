//! Canonical mutation classification and one-to-one method lowering.

use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationSurface;
use medulla_protocol_types::protocol::CypherMode;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol::MethodWriteFamily;

/// Exhaustive durability-domain classifier for mutating methods accepted by a
/// batch adapter. Public mutation inventory tests ensure no mutating method lacks
/// a domain. Methods that coordinate child batches are explicitly `MultiGraph` or
/// `CrossModal`; they are never mistaken for a local graph-row write.
///
/// The domain a method lands in decides which store owns its state and its
/// version counter, so every arm below is a data-routing statement, not a label.
/// `tests::durability_domain_classification_matches_the_golden` pins the whole
/// map so a reclassification cannot arrive as a cleanup.
///
/// # `AddEmbedding` is NOT `SemanticIndex`, and moving it there would break it
///
/// It reads like the obvious home for the semantic family, and RF-RULING-007's
/// slice plan proposed exactly that arm. It is wrong for this method, in both
/// directions, and the reason is the commit ROUTE, not the family name:
///
/// * `AddEmbedding`'s authoritative durable effect is a **graph-shard row
///   write** — `redb_store::supports_atomic_batch_rows` lists it, and
///   `upsert_durable_embedding` writes the vector into the target graph's own
///   `semantic` table inside the same transaction that advances that graph's
///   version. Its authority is the graph, and the graph's counter versions it.
/// * `DurabilityDomain::SemanticIndex` is `forbidden_in_graph_scope()`, so tagging
///   it that way and keeping the graph scope makes `MutationBatch::validate`
///   reject every `AddEmbedding` ("graph mutation scope contains a
///   store-authoritative operation").
/// * Deriving a native scope from the tag instead moves the failure one call
///   later: `AddEmbedding` is `mutation::GATEWAY_ROUTED`, so it commits through
///   `commit_gateway` -> `mutation::commit_mutation` ->
///   `PersistenceBackend::commit_mutation_batch`, and the redb backend's
///   `mutation_batch_graph_name` fails closed on any non-graph scope ("mutation
///   batch is not graph-scoped") — losing the durable embedding write.
///
/// The `Native(SemanticIndex)` producer RF-RULING-007 asks for already exists
/// and is a different write: `compute::semantic_ann_codes::SemanticCodeStore`
/// makes one ANN index GENERATION durable as one admitted maintenance mutation,
/// triggered from the dispatch write tail by
/// `medulla_server::semantic_activation::maybe_activate_after_write`. The embedding and
/// the index built from it are two writes with two authorities; only the second
/// one is store-authoritative.
pub fn domain_for(method: &Method, surface: MutationSurface) -> DurabilityDomain {
    owner_domain(method).unwrap_or_else(|| remaining_default_domain(method, surface))
}

/// Methods whose durable effect belongs to a lifecycle, coordinator or native
/// store owner rather than to the target graph's rows or snapshot.
fn owner_domain(method: &Method) -> Option<DurabilityDomain> {
    Some(match method {
        Method::CreateGraph { .. } | Method::DeleteGraph { .. } => DurabilityDomain::Lifecycle,
        // MEDULLA-BRANCH-MERGE-R001: one row in the branch registry owner file.
        Method::CreateBranch { .. }
        | Method::SetPathGrant { .. }
        | Method::BranchWrite { .. }
        | Method::BranchMerge { .. }
        | Method::SubmitChangeset { .. }
        | Method::RevertChangeset { .. }
        | Method::ImportGitHistory { .. }
        | Method::SubmitSymbolEdit { .. } => DurabilityDomain::ControlPlane,
        Method::MultiGraphBatchUpdate { .. } => DurabilityDomain::MultiGraph,
        Method::Commit { .. } => DurabilityDomain::CrossModal,
        // Wire-unconditional, same reason as the `datascience`/`finance`/etc.
        // notes below: `medulla-capabilities` forces `medulla-types/blob` on unconditionally
        // for its policy ledger, regardless of whether this root crate's own
        // `blob` feature is enabled -- a `blob`-off `server` build still carries
        // these variants and must still claim them here (EH-319).
        Method::BlobBegin { .. }
        | Method::BlobChunkPut { .. }
        | Method::BlobCommit { .. }
        | Method::BlobRef { .. }
        | Method::BlobUnref { .. }
        | Method::MediaPut { .. }
        | Method::MediaTombstone { .. }
        | Method::BlobGc => DurabilityDomain::BlobStore,
        // Wire-unconditional, same reason as `blob` just above: `medulla-capabilities`
        // forces `medulla-types/kv` on unconditionally too (EH-319).
        Method::KvPut { .. }
        | Method::KvDelete { .. }
        | Method::KvCas { .. }
        | Method::KvDeclareNamespace { .. } => DurabilityDomain::KvStore,
        // `TsAppend`/`TsEvict`/`TsDeleteSeries` are wire-unconditional (only the
        // SERVER-SIDE handling is gated behind `tsdb`; a slim build still carries
        // the variant and routes it to the "not built" catch-all downstream) --
        // this arm must be too, or a `tsdb`-off build leaves them with no arm at
        // all now that the match below is exhaustive.
        Method::TsAppend { .. }
        | Method::TsEvict { .. }
        | Method::TsDeleteSeries { .. }
        | Method::TsDefineSeries { .. }
        | Method::TsDefineStateSpace { .. } => DurabilityDomain::TimeSeries,
        #[cfg(feature = "jobs")]
        Method::AnalyticsJob { .. } => DurabilityDomain::AnalyticsJob,
        // MEDULLA-DURABLE-KERNEL-R072: the served task queue is a typed facade over
        // the same jobs.redb store, so its writes commit in the analytics-job owner.
        Method::TaskQueueEnqueue { .. }
        | Method::IngestEnqueue { .. }
        | Method::StartSourceDrain { .. }
        | Method::TaskQueueClaim { .. }
        | Method::TaskQueueAck { .. }
        | Method::DeadLetterRedrive { .. }
        | Method::TaskQueueRenew { .. }
        | Method::SetSchedulerConfig { .. } => DurabilityDomain::AnalyticsJob,
        _ => return service_owner_domain(method),
    })
}

/// Control-plane, SQL, RDF and broker owners.
fn service_owner_domain(method: &Method) -> Option<DurabilityDomain> {
    Some(match (method.write_family(), method) {
        (
            Some(
                MethodWriteFamily::WorkItemSubmission
                | MethodWriteFamily::WorkItemLease
                | MethodWriteFamily::WorkItemResource
                | MethodWriteFamily::CapacityLease,
            ),
            _,
        ) => DurabilityDomain::ControlPlane,
        // `Sql` is likewise wire-unconditional (gated only downstream behind
        // `query`); see the `Ts*` note above -- same reason, same fix.
        (_, Method::Sql { .. }) => DurabilityDomain::SqlCatalog,
        // EH-319 CORRECTION: this arm's previous comment claimed `query` is
        // "nothing forcing that feature on unconditionally", but
        // `medulla-capabilities`'s `[dependencies.medulla-types] features` list DOES
        // include `"query"` (the same list that forces `rdf` on for
        // `AddTriples`/etc. below) -- that was the mistaken assumption, not a
        // real difference from `Sql`. `SqlSourceBatch` is wire-unconditional in
        // any `server` build for the identical reason, so it keeps `Sql`'s
        // unconditional arm rather than a separate feature-gated one.
        (_, Method::SqlSourceBatch { .. }) => DurabilityDomain::SqlCatalog,
        // Wire-unconditional, same reason as the `datascience`/`finance`/etc.
        // notes above: `full` does not list plain `rdf` (only `rdf-xml`/
        // `sparql-*`/etc.), but `medulla-capabilities` forces `medulla-types/rdf` on
        // regardless.
        (_, Method::AddTriples { .. } | Method::RemoveTriples { .. } | Method::DropNamedGraph) => {
            DurabilityDomain::RdfDataset
        }
        // Wire-unconditional, same reason as `SqlSourceBatch` above:
        // `medulla-capabilities` forces `medulla-types/broker` on unconditionally, so
        // every Broker-family variant exists in any `server` build regardless
        // of this root crate's own `broker` feature (EH-319; previously a
        // `--no-default-features --features server` build failed to compile
        // here with `non-exhaustive patterns` once the constrained-parallelism
        // harness fix let the slim-server lint step run to completion).
        (Some(MethodWriteFamily::Broker), _) => DurabilityDomain::Broker,
        _ => return None,
    })
}

/// Every remaining `Method` variant `owner_domain` didn't claim
/// (query/analytics/mining/finance/... surfaces, and the plain graph-row CRUD
/// family): none of them is routed to a store-specific domain, so all of them
/// fall through to the surface-keyed default. Naming them here (instead of
/// `_`) keeps that default AND makes the dispatch exhaustive -- a future
/// `Method` variant is a compile error at this match, not a silent default.
fn remaining_default_domain(method: &Method, surface: MutationSurface) -> DurabilityDomain {
    match method {
        // Every other `Method` variant (query/analytics/mining/finance/... surfaces,
        // and the plain graph-row CRUD family) was never routed to a store-specific
        // domain: it always fell through to the surface-keyed default below. Naming
        // them here (instead of `_`) keeps that default AND makes the dispatch
        // exhaustive -- a future `Method` variant is a compile error at this match,
        // not a silent default.
        #[cfg(feature = "asr-whisper")]
        Method::Asr { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/blob` on unconditionally (EH-319).
        Method::BlobFetchEnd { .. }
        | Method::BlobChunkGet { .. }
        | Method::BlobFetchBegin { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/broker` on unconditionally (EH-319).
        Method::StreamCommittedOffset { .. } | Method::StreamRead { .. } => {
            default_mutation_domain(surface)
        }
        // `GetMatView`/`CreateMatView`/`DistributedCompute`/`RefreshMatView` are
        // wire-unconditional too, for a reason `cargo tree -e features -p medulla-types`
        // makes visible but a Cargo.toml grep does not: this crate's own
        // `medulla-capabilities` dependency (linked unconditionally by the `server`
        // feature, which this whole module already requires -- see `src/lib.rs`'s
        // `#[cfg(feature = "server")] pub mod server;`) forces `medulla-types/compute-dist`
        // on in its base `[dependencies.medulla-types] features` list, deliberately
        // unconditionally: `crates/medulla-capabilities/Cargo.toml`'s policy ledger must
        // see every `Method` variant regardless of serving tier, exactly like the
        // `Ts*` note above. That forcing is NOT gated by this root crate's own
        // `compute-dist` feature (which additionally pulls `raft`/openraft for the
        // real cross-shard Pregel engine -- `compute-dist = ["raft",
        // "medulla-types/compute-dist"]`), so these variants exist in ANY `server` build,
        // `full` included, even though `full` does not list `compute-dist` and the
        // main/default build must link no openraft (see the root Cargo.toml's
        // `cluster`-layer comment). A `#[cfg(feature = "compute-dist")]` gate here
        // was therefore always false under `--no-default-features --features full`
        // while the variants were still present -- the non-exhaustive-match defect
        // this comment replaces. Gating medulla-capabilities' forcing behind its own
        // mirrored `compute-dist` companion feature (the same fix already applied to
        // `jobs`/`statechart`/`quantum-agent-api`/`viz`/`asr-native` there) would let
        // this arm go back to being feature-gated, but that is a contract-regenerating
        // change to a crate this lane does not own the artifacts for; tracked instead
        // of done here (see WRAPUP).
        Method::GetMatView { .. }
        | Method::CreateMatView { .. }
        | Method::DistributedCompute { .. }
        | Method::RefreshMatView { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/cost` on unconditionally (EH-319).
        Method::ResourceStatsPage { .. } => default_mutation_domain(surface),
        // Wire-unconditional: `medulla-capabilities` forces `medulla-types/datascience` on
        // unconditionally for its policy ledger (its `[dependencies.medulla-types]`
        // features list), which this root crate's own `datascience` feature does
        // not gate -- `full` does not list `datascience` at all. Same bug class as
        // the `compute-dist`/`Quantum` notes elsewhere in this file.
        Method::DsFitEstimator { .. } | Method::DsPredictEstimator { .. } => {
            default_mutation_domain(surface)
        }
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/epistemic` on unconditionally (EH-319).
        Method::TxnMaterializeBelief { .. }
        | Method::StaleMaterializations
        | Method::MaterializationStatus { .. }
        | Method::RecomputeMaterialization { .. }
        | Method::CausalEstimate { .. }
        | Method::ExplainBelief { .. }
        | Method::CausalCounterfactual { .. }
        | Method::CausalVerify { .. }
        | Method::JustifyClaim { .. }
        | Method::EpistemicStatus { .. }
        | Method::ExplainEvidence { .. }
        | Method::RankByProvenance { .. }
        | Method::WhatChanged { .. }
        | Method::ResolveConflict { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/federation` on unconditionally (EH-319).
        Method::RegisterForeignSource { .. } | Method::RegisterGraphView { .. } | Method::ShareForeignSource { .. } | Method::UnshareForeignSource { .. } | Method::ForeignSourceDetach { .. } => {
            default_mutation_domain(surface)
        }
        // EH-572 is a read-only, owner-scoped source query with no durable
        // effect; it belongs to the same surface-keyed default as other reads.
        Method::QueryForeignColumns { .. }
        | Method::VerifySourceQueryApproval { .. }
        | Method::ForeignReadOpen { .. }
        | Method::ForeignReadChunk { .. }
        | Method::ForeignReadComplete { .. }
        | Method::ForeignReadAbort { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `full` does not
        // list `finance`, but `medulla-capabilities` forces `medulla-types/finance` on
        // regardless.
        Method::FinanceMatchOrders { .. }
        | Method::FinanceForensicReport { .. }
        | Method::FinanceMarket { .. }
        | Method::FinanceSignalModels { .. }
        | Method::NumericEvaluate { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `full` does not
        // list `graphlearn`, but `medulla-capabilities` forces `medulla-types/graphlearn` on
        // regardless.
        Method::GraphLearnPredict { .. }
        | Method::GraphLearnPredictNary { .. }
        | Method::GraphLearnFit { .. } => {
            default_mutation_domain(surface)
        }
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/graphql` on unconditionally (EH-319).
        Method::GraphQl { .. } => default_mutation_domain(surface),
        #[cfg(feature = "knowledge-batch")]
        Method::KnowledgeStream { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/kv` on unconditionally (EH-319).
        Method::KvScan { .. } | Method::KvGet { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `GetMatView`/etc. above and
        // `datascience` below: `medulla-capabilities` forces `medulla-types/matview` on
        // unconditionally too (EH-319).
        Method::PlanMatViewRefresh { .. }
        | Method::PlanMatViewGet { .. }
        | Method::PlanMatViewDefine { .. }
        | Method::PlanMatViewDrop { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `full` does not
        // list `mining`, but `medulla-capabilities` forces `medulla-types/mining` on
        // regardless.
        Method::MineProcess { .. }
        | Method::MineForecast { .. }
        | Method::MineSubgraph { .. }
        | Method::MineEntityResolve { .. }
        | Method::MineAnomaly { .. }
        | Method::MineClassifyPredict { .. }
        | Method::MineReduce { .. }
        | Method::MineRiskPropagation { .. }
        | Method::MineCommunity { .. }
        | Method::MineCausalImpact { .. }
        | Method::MineOntologyGap { .. }
        | Method::MineSequence { .. }
        | Method::MineAssociate { .. }
        | Method::MineClassifyFit { .. }
        | Method::ProcessConformance { .. }
        | Method::MineCluster { .. }
        | Method::MineRetrievalQuality { .. }
        | Method::MineRootCause { .. }
        | Method::MineText { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `full` does not
        // list `ml-pipeline`, but `medulla-capabilities` forces `medulla-types/ml-pipeline`
        // on regardless.
        Method::MiningPipelineTrain { .. }
        | Method::MiningPipelineServe { .. }
        | Method::MiningPipelinePredict { .. }
        | Method::MiningPipelineEvaluate { .. }
        | Method::MiningPipelineCompare { .. } => default_mutation_domain(surface),
        #[cfg(feature = "modality-serving")]
        Method::ServedModality { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/obda` on unconditionally (EH-319).
        Method::SparqlVirtual { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/owl` on unconditionally (EH-319).
        Method::OwlReasonDistributed { .. }
        | Method::OwlExplain { .. }
        | Method::OwlReason { .. }
        | Method::TxnAxiom { .. } => default_mutation_domain(surface),
        // Same bug class as the `Asr` note above (see git history): this root
        // crate's bare `quantum` feature only pulls `dep:medulla-quantum-core` (the IR +
        // planner, `quantum = ["dep:medulla-quantum-core"]`) and never forwards
        // `medulla-types/quantum`. Only `quantum-agent-api` does
        // (`["quantum-sim", "server", "medulla-types/quantum", "medulla-capabilities/quantum"]`,
        // root Cargo.toml) -- it is the ONE feature that makes `Method::Quantum`
        // reachable at all. Gating on bare `quantum` was always wrong: it let this
        // arm compile under `--features quantum,server` even though `Method::Quantum`
        // does not exist there (medulla-capabilities deliberately excludes `quantum` from
        // its unconditional medulla-types forcing, exactly like `jobs`/`statechart`, so
        // nothing else turns the variant on) -- a real non-exhaustive-match defect
        // that `--all-features`/`full` both mask because they also enable
        // `quantum-agent-api`.
        #[cfg(feature = "quantum-agent-api")]
        Method::Quantum { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `Sql`/`SqlSourceBatch` above:
        // `medulla-capabilities` forces `medulla-types/query` on unconditionally (EH-319).
        Method::Uql { .. }
        | Method::TxnUql { .. }
        | Method::TxnPlanWriteback { .. }
        | Method::TxnUnifiedQuery { .. }
        | Method::UnifiedQuery { .. }
        | Method::ExplainProvenanceByIds { .. }
        | Method::ExplainProvenance { .. }
        | Method::ExplainPlan { .. }
        | Method::ColumnLineage { .. }
        | Method::CrossSourceQuestion { .. }
        | Method::SupplyChainImpact { .. }
        | Method::CatalogUsage { .. }
        | Method::CatalogRead { .. }
        | Method::SchemaContext { .. }
        | Method::AwaitWatermark { .. }
        | Method::ExplainPolicy { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `full` does not
        // list plain `rdf` (only `rdf-xml`/`sparql-*`/etc.), but `medulla-capabilities`
        // forces `medulla-types/rdf` on regardless.
        Method::RunRules { .. } | Method::GetRdf => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/security` on unconditionally (EH-319).
        Method::AuditProveInclusion { .. }
        | Method::AuditVerify
        | Method::AuditReadEvent { .. }
        | Method::AuditList { .. }
        | Method::ObserverAppend { .. }
        | Method::ObserverList { .. }
        | Method::AuditAppend { .. } => {
            default_mutation_domain(surface)
        }
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/sparql` on unconditionally (EH-319).
        Method::Sparql { .. } | Method::TxnConstruct { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/sqlite-file` on unconditionally (EH-319).
        Method::ImportSqliteFile { .. } | Method::ExportSqliteFile { .. } => {
            default_mutation_domain(surface)
        }
        #[cfg(feature = "statechart")]
        Method::Statechart { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/streaming` on unconditionally (EH-319).
        Method::RegisterContinuousQuery { .. }
        | Method::CepUnsubscribe { .. }
        | Method::ReadContinuousQuery { .. }
        | Method::DropTrigger { .. }
        | Method::CepSubscribe { .. }
        | Method::RegisterTrigger { .. }
        | Method::CepPoll { .. }
        | Method::FiredTriggers { .. }
        | Method::Watch { .. }
        | Method::ListTriggers { .. }
        | Method::DropContinuousQuery { .. }
        | Method::CdcRead { .. } => default_mutation_domain(surface),
        #[cfg(feature = "viz")]
        Method::Viz { .. } => default_mutation_domain(surface),
        // Wire-unconditional, same reason as `datascience` above: `medulla-capabilities`
        // forces `medulla-types/wasm-udf` on unconditionally (EH-319).
        Method::RunUdf { .. } | Method::RegisterUdf { .. } => default_mutation_domain(surface),
        Method::ApplyMultisigMutation { .. }
        | Method::AddEmbedding { .. }
        | Method::DeclareEmbeddingSpace { .. }
        | Method::JoinChannel { .. }
        | Method::AddSceneObject { .. }
        | Method::VerifyWorkItemClaimCapability { .. }
        | Method::FromMsgpack { .. }
        | Method::BatchUpdate { .. }
        | Method::DsAdamStep { .. }
        | Method::ClusterHierarchyRefresh { .. }
        | Method::TxnBlobRef { .. }
        | Method::Maintain { .. }
        | Method::AgentComponent { .. }
        // MEDULLA-DURABLE-KERNEL-R094.7: the same native agent_library.redb
        // write as the component layer beside it.
        | Method::ConceptLineage { .. }
        | Method::BeginTxn { .. }
        | Method::AddNode { .. }
        | Method::FinanceHawkesMle { .. }
        | Method::CleanupDevelopmentLane { .. }
        | Method::TxnAddEmbedding { .. }
        | Method::ConnectedComponents
        | Method::DecaySweep { .. }
        | Method::GetNodesByLabel { .. }
        | Method::ApplyLedger { .. }
        | Method::ResourceReservationStatus { .. }
        | Method::TxnAddEdge { .. }
        | Method::FinanceMarkovTransitionMatrix { .. }
        | Method::DsCrossEntropy { .. }
        | Method::RemoveNode { .. }
        | Method::TouchNodes { .. }
        | Method::CatalogRemove { .. }
        | Method::DsSgdStep { .. }
        | Method::GetEdgeProperties { .. }
        | Method::InvalidateEdge { .. }
        | Method::Consolidate { .. }
        | Method::DsLinearRegression { .. }
        | Method::FinanceBreakevenAlpha { .. }
        | Method::DsLogSoftmax { .. }
        | Method::DsSoftmax { .. }
        | Method::FinanceCrossSectionalRank { .. }
        | Method::FinishDevelopmentLane { .. }
        | Method::LeaveChannel { .. }
        | Method::RunDatalogReasoning { .. }
        | Method::RunTemporalRules { .. }
        | Method::GraphColoring
        | Method::FinanceLogitQuotes { .. }
        | Method::FinanceOptimizePortfolio { .. }
        | Method::TxnAddNode { .. }
        | Method::RaftAddLearner { .. }
        | Method::Reshard { .. }
        | Method::ResolveCandidates { .. }
        | Method::SemanticIndex { .. }
        | Method::FinanceQueueImbalance { .. }
        | Method::OutDegree { .. }
        | Method::SendMessage { .. }
        | Method::WorldTransform { .. }
        | Method::FinanceVwap { .. }
        | Method::FinanceDrawdownSeries { .. }
        | Method::DecayNode { .. }
        | Method::BusRegister { .. }
        | Method::BusHeartbeat { .. }
        | Method::BusRoster { .. }
        | Method::ReadMemorySnapshot { .. }
        | Method::ListMemorySnapshots { .. }
        | Method::SyncMemorySnapshot { .. }
        | Method::SyncMemorySnapshotStore { .. }
        | Method::FinanceMomentum { .. }
        | Method::ObserveScreen { .. }
        | Method::GetEdgePropertiesBatch { .. }
        | Method::MinimumSpanningTree
        | Method::FinanceCombineAlphas { .. }
        | Method::QueryDevelopmentLane { .. }
        | Method::AgentLibrary { .. }
        | Method::FinanceExpectedPnlRate { .. }
        | Method::DiffAgainst { .. }
        | Method::Health
        | Method::IngestWorkerStatus
        | Method::DsTrainTestSplit { .. }
        | Method::GetContextView { .. }
        | Method::CloseChannel { .. }
        | Method::ClaimNext { .. }
        | Method::Batch { .. }
        | Method::FinanceMaxDrawdown { .. }
        | Method::MintWorkItemClaimCapability { .. }
        | Method::ClusterHierarchyClusters { .. }
        | Method::HasNode { .. }
        | Method::SceneChildren { .. }
        | Method::RaftChangeMembership { .. }
        | Method::FinanceSabrSmile { .. }
        | Method::RenewDevelopmentLane { .. }
        | Method::FinanceMarketImpact { .. }
        | Method::RebalancePlan { .. }
        | Method::SemanticSearch { .. }
        | Method::BetweennessCentrality
        | Method::NodeCount
        | Method::NodeCountBySource
        | Method::EmbeddingSpaceGet { .. }
        | Method::GetPredecessors { .. }
        | Method::ReconcileCapacity { .. }
        | Method::GetNodes
        | Method::ApplyMutation { .. }
        | Method::RdfStageChunk { .. }
        | Method::RdfStageCommit { .. }
        | Method::TxnRemoveEdge { .. }
        | Method::PruneByLifecycle { .. }
        | Method::TxnAddMeasurement { .. }
        | Method::DsKlDivergence { .. }
        | Method::ParseFile { .. }
        | Method::FinanceBayesianKelly { .. }
        | Method::AgentGraph { .. }
        | Method::Ping
        | Method::EngineCapabilities
        | Method::PageRank { .. }
        | Method::SummaryChildren { .. }
        | Method::FinanceAlphaCombinationEngine { .. }
        | Method::QueryWorkItemReservation { .. }
        | Method::ApplyChangeEnvelopes { .. }
        | Method::ApplyChangeEnvelopeDraft { .. }
        | Method::ApplyChangeEnvelopeDrafts { .. }
        | Method::GetShortestPath { .. }
        | Method::TsGapFill { .. }
        | Method::GetChangeCursor { .. }
        | Method::PlacementAdmin { .. }
        | Method::ListChannels
        | Method::GetLedger
        | Method::ShaclValidate { .. }
        | Method::OntologyInspect { .. }
        | Method::OntologyCanonicalHash { .. }
        | Method::FinanceConvergenceGate { .. }
        | Method::FinanceGlostenMilgromSpread { .. }
        | Method::FinanceCvar { .. }
        | Method::RegisterServer { .. }
        // EH-345: like `RegisterServer`, its writes self-translate into graph
        // primitives against `__commons__`, which carry their own domain.
        | Method::FleetCatalog { .. }
        | Method::PolicyEvolution { .. }
        | Method::Reparent { .. }
        | Method::FinanceSurveillanceRisk { .. }
        | Method::AddEdge { .. }
        | Method::CapacityStatus { .. }
        | Method::FinanceVar { .. }
        | Method::DsPca { .. }
        | Method::ObserveDevelopmentLane { .. }
        | Method::Backup { .. }
        | Method::MatchOntologyTerms { .. }
        | Method::IndexRepository { .. }
        | Method::ClearLedger
        | Method::RegisterIdentity { .. }
        | Method::FinanceSabrCalibrate { .. }
        | Method::SetPose { .. }
        | Method::TxnCas { .. }
        | Method::PersonalizedPageRank { .. }
        | Method::GetSuccessors { .. }
        | Method::FinanceTwap { .. }
        | Method::FinanceOrderBookImbalance { .. }
        | Method::Fork
        | Method::RbacAdmin { .. }
        | Method::RbacElevation { .. }
        | Method::Identity { .. }
        | Method::GovernedChange { .. }
        | Method::FinanceRiskParity { .. }
        | Method::ReserveDevelopmentLane { .. }
        | Method::NlQuery { .. }
        | Method::NlQueryExplain { .. }
        | Method::NlQueryPlan { .. }
        | Method::FinanceMeanReversion { .. }
        | Method::FinanceHardimanBouchaud { .. }
        | Method::DsDpoLoss { .. }
        | Method::SupersedeEdge { .. }
        | Method::DiscountedReturn { .. }
        | Method::CatalogReassign { .. }
        | Method::RemoveEdge { .. }
        | Method::EdgeCount
        | Method::PlacementRoute { .. }
        | Method::AppendStep { .. }
        | Method::ParseFiles { .. }
        | Method::Metrics
        | Method::CancelRequest { .. }
        | Method::DegreeCentrality { .. }
        | Method::Restore { .. }
        | Method::ReleaseHold { .. }
        | Method::GetBlastRadius { .. }
        | Method::EvictLRU { .. }
        | Method::FinancePairsTrading { .. }
        | Method::DegreeCentralityAll
        | Method::ClusterMembers
        | Method::ListRegisteredServers { .. }
        | Method::FinanceMicropriceSeries { .. }
        | Method::TsRange { .. }
        | Method::IcvConfigure { .. }
        | Method::ShexValidate { .. }
        | Method::DevelopmentLaneStatus { .. }
        | Method::CommunityDetection { .. }
        | Method::NodeIds
        | Method::TsAsofJoin { .. }
        | Method::InDegree { .. }
        | Method::FinanceRealizedVolTick { .. }
        | Method::TsWindow { .. }
        | Method::GetNeighborsBatch { .. }
        | Method::GetNodeProperties { .. }
        | Method::GetIdentity { .. }
        | Method::GraphOwnershipPlan { .. }
        | Method::GetDelegationRecord { .. }
        | Method::CheckAccess { .. }
        | Method::CheckResourceAccess { .. }
        | Method::TsListSeries
        | Method::UpdateDevelopmentLaneQuota { .. }
        | Method::Reconcile { .. }
        | Method::UnionGetNodesByLabel { .. }
        | Method::StartTrajectory { .. }
        | Method::BestTrajectory { .. }
        | Method::FinanceGltQuotes { .. }
        | Method::TopologicalSort
        | Method::Vf2SubgraphMatch { .. }
        | Method::RebalanceExecute { .. }
        | Method::FinanceSpreadReversion { .. }
        | Method::FinanceStressTest { .. }
        | Method::GetSubgraph { .. }
        | Method::GetNeighborhood { .. }
        | Method::FinanceBlackLitterman { .. }
        | Method::UnionGetNeighbors { .. }
        | Method::FinanceOfiSeries { .. }
        | Method::FinanceEmpiricalKelly { .. }
        | Method::FinanceKellyFraction { .. }
        | Method::FinancePositionSize { .. }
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
        | Method::ContextFacts { .. }
        // MEDULLA-UNIFIED-DATA-PLANE-R701.3: a read; every recommendation is a proposal.
        | Method::StandardsDrift { .. }
        // MEDULLA-ORCH-VOCAB-R009.100: a read of the caller's projection; it commits nothing.
        | Method::RunTraceExport { .. }
        // MEDULLA-ORCH-VOCAB-R811.1: a read of the caller's projection; it commits nothing.
        | Method::RunMetrics { .. }
        // MEDULLA-INGEST-WORKER-R003.21: a read of the caller's projection; it commits nothing.
        | Method::NodeBody { .. }
        | Method::ReadSpan { .. }
        | Method::AtomContext { .. }
        // MEDULLA-CQ-ORCH-R705.6: an import commits as one request-graph
        // `BatchUpdate`; an export commits nothing.
        | Method::ArchitectureModelImport { .. }
        // MEDULLA-CQ-ORCH-R700.3: a compile commits as one request-graph `BatchUpdate`.
        | Method::ProcessCompile { .. }
        | Method::ProcessModelImport { .. }
        | Method::ProcessDocumentImport { .. }
        // MEDULLA-ORCH-VOCAB-R009.101.1: a session batch commits as one request-graph `BatchUpdate`.
        | Method::IndexHarnessSessionBatch { .. }
        // MEDULLA-SRC-AUTH-R012.6: a sync commits as one request-graph `BatchUpdate`.
        | Method::SourceSync { .. }
        | Method::ProcessModelDeploy { .. }
        // MEDULLA-DURABLE-KERNEL-R700.3: a cleanup step commits as one request-graph `BatchUpdate`.
        | Method::RetentionCleanupRun { .. }
        // MEDULLA-SRC-AUTH-R801: a reviewed policy source binds as one node commit.
        | Method::PolicySourceBind { .. }
        | Method::ArchitectureModelExport { .. }
        | Method::ProcessModelExport { .. }
        | Method::ProcessDocumentExport { .. }
        | Method::ArchitectureView { .. }
        | Method::OpenGraphSnapshot
        | Method::ReadGraphChanges { .. }
        | Method::GraphLiveLimits
        // MEDULLA-ORCH-VOCAB-R820.3: answers engine configuration; it commits nothing.
        | Method::UsageLiveLimits
        | Method::BranchDiff { .. }
        | Method::BranchReadAt { .. }
        | Method::ReadTree { .. }
        | Method::ReadPathHistory { .. }
        | Method::ReadBlame { .. }
        | Method::ListPathGrants { .. }
        | Method::BisectStep { .. }
        | Method::GitExportPack { .. }
        | Method::GitRefsList { .. }
        | Method::FinanceDistributionShift { .. }
        | Method::FinancePatternClassify { .. }
        | Method::FinanceProfitAttribution { .. }
        | Method::FinanceDownsideDeviation { .. }
        | Method::Reinforce { .. }
        | Method::FinanceEfficientFrontier { .. }
        | Method::CreateNodeIfAbsent { .. }
        | Method::Rollback { .. }
        | Method::ToMsgpack
        | Method::GetContentVersion { .. }
        | Method::ListGraphs
        | Method::CatalogList
        | Method::DsGrpoSurrogate { .. }
        | Method::FinanceMonteCarloVar { .. }
        | Method::GetNeighbors { .. }
        | Method::FinanceRiskMetrics { .. }
        | Method::StronglyConnectedComponents
        | Method::FindCycle
        | Method::Discover { .. }
        | Method::ContextCompile { .. }
        | Method::RetrievalContextSearch { .. }
        | Method::IndexlessRetrieve { .. }
        | Method::SynthesizeSearchTask { .. }
        | Method::RetrievalRound { .. }
        | Method::CorpusRetrieve { .. }
        | Method::SourceCoverage { .. }
        | Method::ListForeignSources { .. }
        | Method::GetForeignSource { .. }
        | Method::ProbeForeignSource { .. }
        | Method::ForeignSourceParity { .. }
        | Method::CodeContext { .. }
        | Method::BookmarkSemanticSearch { .. }
        | Method::BookmarkRelations { .. }
        // MEDULLA-MEDIA-VOCAB-R001.103, R001.104: reads of stored records; they commit nothing.
        | Method::CodeExplanationRead { .. }
        | Method::CodeExplanationNotes { .. }
        | Method::DesignSkillSequenceRead { .. }
        | Method::DesignArtifactRead { .. }
        | Method::CodeHealthSweep { .. }
        | Method::CodeNavigation { .. }
        | Method::Diagnose { .. }
        | Method::EncodedDocumentSearch { .. }
        | Method::ProjectionRead { .. }
        | Method::ViewportQuery { .. }
        | Method::ResolveViewportSelection { .. }
        | Method::CompactNodesByType { .. }
        | Method::CreateChannel { .. }
        | Method::FinanceKyleLambda { .. }
        | Method::GetEdgesPage { .. }
        | Method::CreateSummaryNode { .. }
        | Method::GetChannelMessages { .. }
        | Method::SummariesAtLevel { .. }
        | Method::DsKMeans { .. }
        | Method::FinanceAvellanedaStoikov { .. }
        | Method::CypherQuery { .. }
        // MEDULLA-FEDERATED-QUERY-R701.3: graph-row writes through the staged query gateway.
        | Method::LiveArtifactPut { .. }
        | Method::LiveArtifactGet { .. }
        | Method::LiveArtifactRefresh { .. }
        // MEDULLA-FEDERATED-QUERY-R708.3: stored-query records through the staged query gateway.
        | Method::StoredQueryPut { .. }
        | Method::ApproveEntityLink { .. }
        // MEDULLA-FEDERATED-QUERY-R039.2.5: document-vector nodes through the staged query gateway.
        | Method::EncodeDocument { .. }
        | Method::StoredQueryCall { .. }
        // MEDULLA-FEDERATED-QUERY-R708.12: two reads and the retirement tombstone write.
        | Method::StoredQueryGet { .. }
        | Method::StoredQueryList { .. }
        | Method::StoredQueryRetire { .. }
        // MEDULLA-FEDERATED-QUERY-R700.3: argument map write; the reads are query-family.
        | Method::ArgumentMapPut { .. }
        // MEDULLA-FEDERATED-QUERY-R705.3: feedback record write.
        | Method::RetrievalFeedbackRecord { .. }
        | Method::ArgumentMapGet { .. }
        | Method::ArgumentMapEvaluate { .. }
        | Method::GetEdges
        | Method::DsComputeStats { .. }
        | Method::AgentTemplate { .. }
        // RF-ADR-010's Decide layer (S1): all `Stability::Internal`, `NO_CONSUMER`,
        // refusal-only dispatch arms in this wave -- none of them serves a write
        // yet, so none has an authority to route to other than the surface-keyed
        // default (the same treatment `AgentComponent`/`AgentLibrary`/
        // `AgentGraph`/`AgentTemplate` above already get, despite each of THEM
        // being a native write too: this classifier's `ControlPlane` domain is
        // reserved for the WorkItem/capacity-lease control-plane redb, a
        // DIFFERENT physical store than agent_library.redb, so a native write
        // there does not by itself imply `ControlPlane` here -- see the four
        // Agent* arms' own precedent). Examined individually, not defaulted
        // reflexively:
        //  * `AgentAssemble`/`Decide`/`GraphSchemaList`/`GraphSchemaGet`/`GraphSchemaClasses` read only,
        //    commit nothing.
        //  * `Solve` is pure compute: no store, no clock, no float.
        //  * `DecisionCommit`/`ConnectorPack` DO write natively (agent_library.redb,
        //    one WTX per their own doc comments) -- same store family, same
        //    treatment as the four Agent* arms just above.
        //  * `GraphSchema` is "gateway-routed exactly like `IcvConfigure`" per its
        //    own doc comment -- a graph-row/snapshot write through the graph
        //    commit kernel, i.e. exactly what this default already means; see
        //    `IcvConfigure` a few arms below.
        //  * `MutationOutbox`'s `rewind` writes through bounded `medulla-transaction`
        //    transactions (a saga), not a graph or native `MutationBatch` WTX, and
        //    this classifier has no dedicated outbox domain to route it to. The
        //    package that lands `rewind`'s real dispatch arm must revisit this.
        //  * `DecisionFit`/`DecisionEval` commit their job rows, receipts and
        //    drafts through the Agent Library control owner exactly like
        //    `WriteBack`, so they take the same surface-keyed default.
        | Method::AgentAssemble { .. }
        | Method::CapabilityCoverage { .. }
        | Method::AgentExecutionAnswer { .. }
        | Method::RevisionProposalList { .. }
        | Method::GuardrailEntailment { .. }
        | Method::Decide { .. }
        | Method::DecisionCommit { .. }
        | Method::Solve { .. }
        | Method::ConnectorPack { .. }
        // MEDULLA-TYPED-PACKS-R805.1: rbac.redb policy-store records.
        | Method::DataProductRegister { .. }
        | Method::AccessRequestOpen { .. }
        | Method::AccessRequestDecide { .. }
        | Method::SourceIngest { .. }
        | Method::SourceIngestStatus { .. }
        // MEDULLA-UNIFIED-DATA-PLANE-R651.7: lowers to one ChangeEnvelope, which
        // carries its own domains; selection commits nothing.
        | Method::EnrichDocument { .. }
        // MEDULLA-INGEST-WORKER-R002.11 to R002.13: each lowers to one ChangeEnvelope.
        | Method::OntologySample { .. }
        | Method::ProposalRevise { .. }
        | Method::CompetencyCheck { .. }
        // MEDULLA-DECISION-ENGINE-R614.3: lowers to one ChangeEnvelope.
        | Method::SemanticEnrich { .. }
        // MEDULLA-MEDIA-VOCAB-R001.101.3-.5: each lowers to one ChangeEnvelope.
        | Method::MeetingSummaryCommit { .. }
        | Method::MeetingSummaryContext { .. }
        | Method::MeetingTranscriptRevision { .. }
        // MEDULLA-MEDIA-VOCAB-R001.101.7: reads of the transcript surface.
        | Method::MeetingTranscriptRead { .. }
        | Method::MeetingSummaryGet { .. }
        // MEDULLA-UNIFIED-DATA-PLANE-R651.3: lowers to one ChangeEnvelope.
        | Method::DocumentDelete { .. }
        // MEDULLA-REPO-INGEST-R002.100: lowers to one ChangeEnvelope.
        | Method::VerifyIngestReadback { .. }
        // MEDULLA-INGEST-WORKER-R001.1007: lowers to one ChangeEnvelope.
        | Method::DataPrepDeclare { .. }
        // MEDULLA-UNIFIED-DATA-PLANE-R702.3: lowers to one ChangeEnvelope.
        | Method::LineageIngest { .. }
        | Method::SelectWebPages { .. }
        // EH-408/EH-409: self-translates into a request-graph `BatchUpdate`,
        // which carries its own domain.
        | Method::TelemetryDerive { .. }
        | Method::GetTelemetrySnapshot { .. }
        // MEDULLA-UNIFIED-DATA-PLANE-R760.3: incident writes self-translate into a
        // request-graph `BatchUpdate`; the two reads commit nothing.
        | Method::IncidentRecordAnomaly { .. }
        | Method::IncidentCorrelate { .. }
        | Method::IncidentEvidence { .. }
        | Method::IncidentRelatedClaims { .. }
        | Method::IncidentSetStatus { .. }
        // MEDULLA-UNIFIED-DATA-PLANE-R762.3: the quality rule write self-translates
        // into a request-graph `BatchUpdate`.
        | Method::QualityRulePut { .. }
        // MEDULLA-TYPED-PACKS-R652.3: the classification claim ops self-translate
        // into a request-graph `BatchUpdate`.
        | Method::ClassificationClaim { .. }
        // MEDULLA-TYPED-PACKS-R801.3: the glossary ops self-translate into request-graph writes.
        | Method::Glossary { .. }
        // MEDULLA-TYPED-PACKS-R802.3: the stewardship ops self-translate into request-graph writes.
        | Method::Stewardship { .. }
        // MEDULLA-IDENTITY-R753: the credential receipt self-translates into a request-graph write.
        | Method::CredentialReceipt { .. }
        // MEDULLA-TYPED-PACKS-R109.3: the dashboard ops self-translate into request-graph writes.
        | Method::DashboardAsset { .. }
        // MEDULLA-SDLC-R002.3: release and deployment records self-translate
        // into a request-graph `BatchUpdate`.
        | Method::RecordRelease { .. }
        // MEDULLA-SCM-R008: the gate verdict record self-translates likewise.
        | Method::RecordGateVerdict { .. }
        | Method::RecordDeployment { .. }
        // MEDULLA-SDLC-R002.7: the deploy record self-translates likewise; its two reads and the
        // approval gate question (MEDULLA-BUSINESS-OPS-R004) commit nothing.
        | Method::DeployRecordPut { .. }
        | Method::DeployRecordGet { .. }
        | Method::DeployRecordList { .. }
        | Method::ApprovalGateResolve { .. }
        // MEDULLA-DECISION-ENGINE-R901: the goal control self-translates likewise; its two reads
        // commit nothing. MEDULLA-UNIFIED-DATA-PLANE-R790: so does the connector run report.
        | Method::GoalList { .. }
        | Method::GoalIterations { .. }
        | Method::GoalControl { .. }
        | Method::ConnectorRuns { .. }
        | Method::ConnectorRunRecord { .. }
        // MEDULLA-UNIFIED-DATA-PLANE-R790, R791: the run read, the connection and mapping reads
        // commit nothing; the two controls self-translate likewise.
        | Method::ConnectorRunGet { .. }
        | Method::SourceConnectionGet { .. }
        | Method::SourceConnectionList { .. }
        | Method::SourceConnectionControl { .. }
        | Method::SourceMappingGet { .. }
        | Method::SourceMappingControl { .. }
        // MEDULLA-UNIFIED-DATA-PLANE-R792: the action list commits nothing.
        | Method::ActionList { .. }
        // MEDULLA-SDLC-R017.1: the goal record self-translates into a request-graph `BatchUpdate`.
        | Method::GoalPut { .. }
        // MEDULLA-SDLC-R012.8: the project mode record self-translates likewise.
        | Method::ProjectModeSet { .. }
        // MEDULLA-SDLC-R017.3: the proposal record self-translates likewise.
        | Method::ProposalPut { .. }
        // MEDULLA-SDLC-R017.6: the review list commits nothing; the decision self-translates.
        | Method::ProposalList { .. }
        // MEDULLA-IDENTITY-R740: the layered configuration read commits nothing.
        | Method::ConfigLayers { .. }
        // MEDULLA-SDLC-R012.9: the project mode read commits nothing.
        | Method::ProjectModeGet { .. }
        // MEDULLA-SDLC-R014.6: the competency questions commit nothing.
        | Method::SpecQuestion { .. }
        | Method::SpecStatus { .. }
        | Method::DeliveryOpen { .. }
        | Method::DeliveryFeedback { .. }
        | Method::DeliveryReport { .. }
        | Method::DeliveryStop { .. }
        | Method::DeliveryRetry { .. }
        | Method::DeliveryRespond { .. }
        | Method::TriageDefect { .. }
        | Method::DeliveryStatus { .. }
        | Method::DeliveryList { .. }
        | Method::SchemaDriftList { .. }
        | Method::SchemaDriftGet { .. }
        | Method::LifecycleTrace { .. }
        // MEDULLA-SDLC-R003.5: the defect read commits nothing.
        | Method::GetDefect { .. }
        | Method::LandingPolicyPut { .. }
        | Method::PutObservation { .. }
        | Method::FileDefect { .. }
        | Method::TransitionDefect { .. }
        | Method::ProposalDecide { .. }
        // MEDULLA-UNIFIED-DATA-PLANE-R700.3: self-translates into a request-graph `BatchUpdate`.
        | Method::ActionRegister { .. }
        | Method::ActionSubmit { .. }
        // MEDULLA-DURABLE-KERNEL-R072: claimed by `owner_domain` (jobs.redb).
        | Method::TaskQueueEnqueue { .. }
        | Method::IngestEnqueue { .. }
        | Method::StartSourceDrain { .. }
        | Method::TaskQueueClaim { .. }
        | Method::TaskQueueAck { .. }
        | Method::DeadLetterRedrive { .. }
        | Method::DeadLetterList { .. }
        | Method::TaskQueueRenew { .. }
        | Method::SetSchedulerConfig { .. }
        | Method::GetSchedulerConfig
        | Method::IngestQueueDepth { .. }
        | Method::SourceDrainStatus { .. }
        | Method::DowntimeSelections { .. }
        | Method::WorkerRegister { .. }
        | Method::WorkerHeartbeat { .. }
        | Method::AdmitWorkerTask { .. }
        | Method::WriteBack { .. }
        | Method::DecisionFit { .. }
        | Method::DecisionEval { .. }
        | Method::DecisionLog { .. }
        // MEDULLA-DECISION-ENGINE-R801.8: the usage ledger commits in the control owner.
        | Method::Usage { .. }
        // MEDULLA-DECISION-ENGINE-R702.3: correction nodes commit through the graph gateway.
        | Method::CorrectionRecord { .. }
        // MEDULLA-DECISION-ENGINE-R701.3: gap nodes commit through the graph gateway.
        | Method::FailureIngest { .. }
        // MEDULLA-DECISION-ENGINE-R708.3: flag nodes commit through the graph gateway.
        | Method::KnowledgeFlag { .. }
        // MEDULLA-DECISION-ENGINE-R709.3: curation proposal nodes commit through the graph gateway.
        | Method::KnowledgeCuration { .. }
        // MEDULLA-DECISION-ENGINE-R710.3: friction nodes commit through the graph gateway.
        | Method::FrictionReport { .. }
        // MEDULLA-DECISION-ENGINE-R713.3: skill invocations commit through the graph gateway.
        | Method::SkillTelemetry { .. }
        // MEDULLA-DURABLE-KERNEL-R877.4: imported graphs commit through the internal batch path.
        | Method::BundleExport { .. }
        | Method::BundleImport { .. }
        | Method::PublishSkillPackage { .. }
        | Method::Claims { .. }
        | Method::FeatureLedger { .. }
        | Method::Loops { .. }
        | Method::BeliefRevise { .. }
        | Method::GraphSchema { .. }
        // MEDULLA-FINANCE-PRIMITIVES-R004.3.2.9: the replicated put applies as
        // the one gateway `AddNode`/`BatchUpdate` graph write.
        | Method::FinanceRecordPut { .. }
        | Method::GraphSchemaList
        | Method::IcvViolations { .. }
        | Method::GraphSchemaGet { .. }
        | Method::GraphSchemaClasses { .. }
        // EH-219 / graph-os MEDULLA-2/3 typed reads: MVCC snapshot reads that commit
        // nothing, so like every other read they carry the surface-keyed default.
        | Method::GetCurrentPlan { .. }
        | Method::GetRunCheckpoint { .. }
        | Method::GetEffectReceipt { .. }
        | Method::GetAdmittedRequest { .. }
        | Method::TraceCritique { .. }
        | Method::GetRunWorkItem { .. }
        | Method::GetSessionUsage { .. }
        | Method::GetShardWriterWidth { .. }
        | Method::GetWorkItem { .. }
        | Method::ListWorkItemTransitions { .. }
        | Method::ListWorkItems { .. }
        | Method::GetWorkItemOutcome { .. }
        | Method::GetControlLease { .. }
        // EH-400: reads the dependency clock's invalidation feed and class/watermark nodes.
        | Method::FreshnessFeed { .. }
        | Method::ListControlLeases { .. }
        | Method::GapGet { .. }
        | Method::GapList { .. }
        | Method::MutationOutbox { .. }
        // EH-351/EH-352: edge-index maintenance writes the tenant SQL owner
        // file through its own maintenance writes; a search commits nothing.
        | Method::EdgeIndex { .. }
        | Method::EdgeSearch { .. }
        // MEDULLA-DECISION-ENGINE-R166.3: a registration commits as the one
        // request-graph `AddNode` upsert; a read commits nothing.
        | Method::WorkflowRegistry { .. }
        // MEDULLA-DECISION-ENGINE-R656.2: a put commits as one `AddNode` upsert.
        | Method::AssistantProfile { .. }
        // MEDULLA-DECISION-ENGINE-R816: a put commits as one `AddNode` upsert.
        | Method::ObservationState { .. }
        // MEDULLA-DECISION-ENGINE-R173.7: a transition commits as one `AddNode` upsert.
        | Method::HarnessEdit { .. }
        // MEDULLA-DECISION-ENGINE-R651.3: a remember commits as one `AddNode`
        // upsert; recall and export commit nothing.
        | Method::MemoryRemember { .. }
        | Method::MemoryRecall { .. }
        | Method::MemoryExport { .. }
        // MEDULLA-DECISION-ENGINE-R617.9: every operation commits one node or edge write.
        | Method::Participant { .. }
        // MEDULLA-DECISION-ENGINE-R655.4: every participant read commits nothing.
        | Method::ParticipantRead { .. }
        // MEDULLA-FEDERATED-QUERY-R724: a put commits as the one request-graph
        // `AddNode` upsert; a list commits nothing.
        | Method::SchemaProjections { .. }
        // MEDULLA-TYPED-PACKS-R097.700: a run commits as one request-graph
        // `BatchUpdate`; a preview commits nothing.
        | Method::DomainPack { .. } => default_mutation_domain(surface),
        Method::FinanceSabrImpliedVol { .. }
        | Method::CatalogAssign { .. }
        | Method::EvictBelow { .. }
        | Method::Shutdown
        | Method::UnionGetNodeProperties { .. }
        | Method::ClusterHierarchyExpand { .. }
        | Method::FinanceVpinPm { .. }
        | Method::GetNodePropertiesBatch { .. }
        | Method::ApplyChangeEnvelope { .. }
        | Method::TxnRemoveNode { .. }
        | Method::GetChannelMembers { .. }
        | Method::HasNodesBatch { .. }
        | Method::CommunityDetectEphemeral { .. }
        | Method::MineTopology { .. }
        | Method::BatchL2Normalize { .. }
        | Method::HasEdge { .. }
        | Method::ComputeSimilarityEdges { .. }
        | Method::FinanceSignalDecay { .. }
        | Method::FinancePosteriorCredibleInterval { .. }
        | Method::GetChangeEnvelope { .. }
        | Method::CompareAndSetNodeFields { .. }
        | Method::ClearGraph
        | Method::DecayMemories { .. } => default_mutation_domain(surface),
        // `owner_domain` (directly, or via its `service_owner_domain` delegate)
        // already classifies every variant below -- `domain_for`'s
        // `owner_domain(method).unwrap_or_else(...)` never actually reaches this
        // arm for them. They still need a home HERE: this match carries no
        // wildcard (see the module doc comment above `remaining_default_domain`),
        // so it must independently be exhaustive over every `Method` variant --
        // Rust checks each `match` against its own patterns, not against what a
        // caller's control flow already ruled out. Delegating back to
        // `owner_domain` (which itself falls through to `service_owner_domain`
        // for anything it doesn't list directly) keeps this arm correct by
        // construction -- one source of truth -- instead of hand-duplicating a
        // domain value that could silently drift out of sync with it.
        Method::CreateGraph { .. }
        | Method::CreateBranch { .. }
        | Method::SetPathGrant { .. }
        | Method::BranchWrite { .. }
        | Method::BranchMerge { .. }
        | Method::SubmitChangeset { .. }
        | Method::RevertChangeset { .. }
        | Method::ImportGitHistory { .. }
        | Method::SubmitSymbolEdit { .. }
        | Method::DeleteGraph { .. }
        | Method::MultiGraphBatchUpdate { .. }
        | Method::Commit { .. }
        | Method::TsAppend { .. }
        | Method::TsEvict { .. }
        | Method::TsDeleteSeries { .. }
        | Method::TsDefineSeries { .. }
        | Method::TsDefineStateSpace { .. }
        | Method::KgDelegate { .. }
        | Method::SubmitWorkItem { .. }
        | Method::SubmitWorkItems { .. }
        | medulla_protocol_types::capacity_lease_writes!()
        | medulla_store::work_item_kernel_writes!()
        | Method::CommitWorkItemResult { .. }
        | medulla_store::work_item_resource_writes!()
        | Method::Sql { .. }
        | Method::AddTriples { .. }
        | Method::RemoveTriples { .. }
        | Method::DropNamedGraph => owner_domain(method)
            .unwrap_or_else(|| unreachable!("{method:?} is claimed by owner_domain")),
        // Wire-unconditional (`medulla-capabilities` forces `medulla-types/blob` on
        // unconditionally), same reason as `Sql`/`AddTriples` above -- claimed
        // by `owner_domain`'s own now-unconditional arm (EH-319).
        Method::BlobBegin { .. }
        | Method::BlobChunkPut { .. }
        | Method::BlobCommit { .. }
        | Method::BlobRef { .. }
        | Method::BlobUnref { .. }
        | Method::MediaPut { .. }
        | Method::MediaTombstone { .. }
        | Method::BlobGc => owner_domain(method)
            .unwrap_or_else(|| unreachable!("{method:?} is claimed by owner_domain")),
        // Wire-unconditional (`medulla-capabilities` forces `medulla-types/kv` on
        // unconditionally), same reason as `blob` above (EH-319).
        Method::KvPut { .. }
        | Method::KvDelete { .. }
        | Method::KvCas { .. }
        | Method::KvDeclareNamespace { .. } => owner_domain(
            method,
        )
        .unwrap_or_else(|| unreachable!("{method:?} is claimed by owner_domain")),
        #[cfg(feature = "jobs")]
        Method::AnalyticsJob { .. } => owner_domain(method)
            .unwrap_or_else(|| unreachable!("{method:?} is claimed by owner_domain")),
        // Wire-unconditional (`medulla-capabilities` forces `medulla-types/query` on
        // unconditionally); claimed by `service_owner_domain`'s now-unconditional
        // `SqlSourceBatch` arm (EH-319 -- see that arm's comment for why the
        // previous "nothing forces `query` on" premise was wrong).
        Method::SqlSourceBatch { .. } => owner_domain(method)
            .unwrap_or_else(|| unreachable!("{method:?} is claimed by owner_domain")),
        // Wire-unconditional (`medulla-capabilities` forces `medulla-types/broker` on
        // unconditionally); claimed by `service_owner_domain`'s now-unconditional
        // `MethodWriteFamily::Broker` arm (EH-319: this was the exact
        // non-exhaustive-match compile failure under
        // `--no-default-features --features server`).
        Method::DeclareExchange { .. }
        | Method::DeleteExchange { .. }
        | Method::BindQueue { .. }
        | Method::UnbindQueue { .. }
        | Method::Publish { .. }
        | Method::DeclareQueue { .. }
        | Method::PublishEx { .. }
        | Method::BrokerConsume { .. }
        | Method::BrokerAck { .. }
        | Method::BrokerReject { .. }
        | Method::SweepExpired { .. }
        | Method::StreamDeclare { .. }
        | Method::StreamPublish { .. }
        | Method::StreamTrim { .. }
        | Method::StreamCommitOffset { .. }
        | Method::PublishConfirmed { .. }
        | Method::PublishIdempotent { .. }
        | Method::BrokerAckTag { .. }
        | Method::BrokerNackTag { .. }
        | Method::BrokerRenewTag { .. } => owner_domain(method)
            .unwrap_or_else(|| unreachable!("{method:?} is claimed by owner_domain")),
        // `Method::Quantum`/`Method::Asr` exist whenever ANY crate in the build turns on
        // `medulla-types/quantum`/`asr-native` (cargo feature unification: e.g.
        // `wire-complete` under `cargo check --workspace`), independent of this crate's
        // own `quantum-agent-api`/`asr-whisper` features that gate the named arms above.
        // This arm covers exactly that case and is unreachable otherwise.
        #[allow(unreachable_patterns)]
        _ => default_mutation_domain(surface),
    }
}

/// Domain for every `Method` variant with no store-specific home: a plain
/// graph-row mutation inside an explicit transaction lands in `GraphRows`;
/// everything else (including read-only surfaces, which never reach a batch
/// adapter in practice but still need a value for `domain_for`'s exhaustive
/// match) lands in `GraphSnapshot`.
fn default_mutation_domain(surface: MutationSurface) -> DurabilityDomain {
    if matches!(surface, MutationSurface::Transaction) {
        DurabilityDomain::GraphRows
    } else {
        DurabilityDomain::GraphSnapshot
    }
}

/// Safe one-to-one canonical operations lowered before persistence. More complex RDF
/// additions/removals and query-language DML require their parser/planner to emit
/// explicit graph-row methods; they are intentionally not guessed here.
// MEDULLA-CONTRACT-R076.3 (row-19 upward-ref resolution): widened for
// cross-crate use from medulla-server-api's batch_compile::compile.
pub fn lower_canonical_operation(method: Method) -> Method {
    match method {
        // Wire-unconditional, same reason as the `datascience`/`finance`/etc.
        // notes above: `full` does not list plain `rdf` (only `rdf-xml`/
        // `sparql-*`/etc.), but `medulla-capabilities` forces `medulla-types/rdf` on
        // regardless.
        Method::DropNamedGraph => Method::ClearGraph,
        other => other,
    }
}

/// Query/RDF/lifecycle adapters are classified here, not in persistence.  Their
/// operations still use exactly the same Method payload and commit machinery.
pub fn surface_for(method: &Method) -> Option<MutationSurface> {
    match (method.write_family(), method) {
        (
            _,
            Method::Sql { .. }
            | Method::SqlSourceBatch { .. }
            | Method::CypherQuery {
                mode: CypherMode::Write,
                ..
            },
        ) => Some(MutationSurface::Query),
        // Wire-unconditional, same reason as `rdf` below: `medulla-capabilities`
        // forces `medulla-types/graphql` on unconditionally (EH-319).
        (_, Method::GraphQl { .. }) => Some(MutationSurface::Query),
        // Wire-unconditional, same reason as the `datascience`/`finance`/etc.
        // notes above: `full` does not list plain `rdf` (only `rdf-xml`/
        // `sparql-*`/etc.), but `medulla-capabilities` forces `medulla-types/rdf` on
        // regardless.
        (_, Method::AddTriples { .. } | Method::RemoveTriples { .. } | Method::DropNamedGraph) => {
            Some(MutationSurface::Rdf)
        }
        (_, Method::CreateGraph { .. } | Method::DeleteGraph { .. }) => {
            Some(MutationSurface::Lifecycle)
        }
        (
            Some(
                MethodWriteFamily::WorkItemSubmission
                | MethodWriteFamily::WorkItemResource
                | MethodWriteFamily::CapacityLease,
            ),
            _,
        ) => Some(MutationSurface::Job),
        #[cfg(feature = "jobs")]
        (_, Method::AnalyticsJob { .. }) => Some(MutationSurface::Job),
        (
            _,
            Method::TaskQueueEnqueue { .. }
            | Method::IngestEnqueue { .. }
            | Method::StartSourceDrain { .. }
            | Method::TaskQueueClaim { .. }
            | Method::TaskQueueAck { .. }
            | Method::DeadLetterRedrive { .. }
            | Method::TaskQueueRenew { .. }
            | Method::SetSchedulerConfig { .. },
        ) => Some(MutationSurface::Job),
        (_, Method::QueryWorkItemReservation { .. } | Method::ResourceReservationStatus { .. }) => {
            Some(MutationSurface::Query)
        }
        // Wire-unconditional, same reason as `graphql` above: `medulla-capabilities`
        // forces `medulla-types/broker` on unconditionally (EH-319).
        (Some(MethodWriteFamily::Broker), _) => Some(MutationSurface::Broker),
        _ => None,
    }
}

pub fn is_work_item_method(method: &Method) -> bool {
    matches!(
        method.write_family(),
        Some(MethodWriteFamily::WorkItemSubmission | MethodWriteFamily::WorkItemLease)
    )
}

/// Native capacity-cell/lease operations are served by the dedicated redb
/// ledger, not lowered into graph-node mutations.  Keeping the classifier
/// beside the existing WorkItem/resource families prevents a generic gateway
/// from accidentally treating lease authority as ordinary graph data.
pub fn is_capacity_method(method: &Method) -> bool {
    matches!(
        method,
        medulla_protocol_types::capacity_lease_writes!()
            | Method::ReconcileCapacity { .. }
            | Method::CapacityStatus { .. }
    )
}

/// Result-producing native lifecycle mutations that must bypass the graph-core
/// coordinator. Resource reservation methods share the WorkItem transaction
/// kernel, but are not WorkItem state transitions themselves; keeping the
/// classifier distinct lets the durable-applier inventory account for their
/// GraphRedb authority separately.
pub fn is_work_item_mutation_method(method: &Method) -> bool {
    is_work_item_method(method) || is_resource_reservation_method(method)
}

pub fn is_resource_reservation_query_method(method: &Method) -> bool {
    matches!(
        method,
        Method::QueryWorkItemReservation { .. } | Method::ResourceReservationStatus { .. }
    )
}

pub fn is_resource_reservation_method(method: &Method) -> bool {
    matches!(
        method,
        Method::ReserveWorkItemResources { .. }
            | Method::ReleaseWorkItemResources { .. }
            | Method::ReclaimWorkItemResources { .. }
            | Method::QueryWorkItemReservation { .. }
            | Method::ResourceReservationStatus { .. }
            | Method::UpdateResourceHost { .. }
    )
}
