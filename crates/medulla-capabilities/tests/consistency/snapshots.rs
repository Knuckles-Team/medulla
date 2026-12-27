//! Snapshots of the four current classifier surfaces used by consistency checks.

/// Mirrors `src/server/access.rs::requires_write`'s UNCONDITIONAL-true set (both the
/// feature-gated `if matches!(...) { return true; }` blocks -- rdf/kv/broker -- and the
/// final unconditional `matches!(...)` tail). For every one of these, `requires_write`
/// returns `true` no matter what the request's fields are.
pub(crate) const ACCESS_RS_MUTATES_UNCONDITIONAL: &[&str] = &[
    // MEDULLA-FEDERATED-QUERY-R747.3: the staged bulk RDF write is classified a graph write.
    "RdfStageChunk",
    "RdfStageCommit",
    // `requires_write_decision_surface` returns `Some(true)` for both: a belief
    // revision commits its revised set, and Usage append / put_price both write
    // (MEDULLA-DECISION-ENGINE-R801.8).
    "BeliefRevise",
    "Usage",
    "PublishSkillPackage",
    "AddEdge",
    "AddEmbedding",
    "AddNode",
    "AddSceneObject",
    "AddTriples",
    "AppendStep",
    // MEDULLA-FEDERATED-QUERY-R700.3: gateway-routed argument-map upsert.
    "ArgumentMapPut",
    "RetrievalFeedbackRecord",
    "DeclareEmbeddingSpace",
    "ApplyChangeEnvelope",
    // A draft becomes ApplyChangeEnvelope(s) at the request boundary, so it
    // carries their mutation, durability, audit and CDC effects.
    "ApplyChangeEnvelopeDraft",
    "ApplyChangeEnvelopeDrafts",
    "ApplyChangeEnvelopes",
    "ApplyLedger",
    "ApplyMultisigMutation",
    "ApplyMutation",
    "AuditAppend",
    "ObserverAppend",
    "BatchUpdate",
    "BeginTxn",
    "BindQueue",
    "BrokerAck",
    "BrokerAckTag",
    "BrokerConsume",
    "BrokerNackTag",
    "BrokerReject",
    "BrokerRenewTag",
    "BusHeartbeat",
    "BusRegister",
    "CancelWorkItem",
    "RecoverWorkItemLease",
    "DeleteRunCheckpoints",
    "CasWorkItemMetadata",
    "PublishCurrentPlan",
    "IssueHostStartGrant",
    "ApproveSourceQuery",
    "PublishRunCheckpoint",
    "MarkWorkItemEffectStarted",
    "RecordEffectReceipt",
    "SubmitAdmittedRequest",
    "IssueControlLease",
    "TransitionControlLease",
    "PolicyEvolutionStore",
    "GapUpsert",
    "GapTransition",
    "GapSettle",
    "WorkOfferPut",
    "RetireSealedRecord",
    "ClaimNext",
    "Batch",
    "DecisionCommit",
    "ClaimWorkItem",
    "KgDelegate",
    "SubmitWorkItem",
    "SubmitWorkItems",
    "AcquireCapacity",
    "RenewCapacity",
    "ReleaseCapacity",
    "StartCapacity",
    "RevokeCapacity",
    "ReclaimExpiredCapacity",
    "UpdateCapacityCell",
    "ThrottleCapacityCell",
    "MintWorkItemClaimCapability",
    "ClearGraph",
    "ClearLedger",
    "CompactNodesByType",
    "CompareAndSetNodeFields",
    "CommitWorkItemResult",
    "Consolidate",
    "CreateNodeIfAbsent",
    "CreateSummaryNode",
    "DecayMemories",
    "DecayNode",
    "DecaySweep",
    "DeferWorkItem",
    "DeclareExchange",
    "DeclareQueue",
    "DeleteExchange",
    "DeleteGraph",
    "DropNamedGraph",
    "EvictBelow",
    "FromMsgpack",
    "ImportSqliteFile",
    "IcvConfigure",
    "GraphSchema",
    "InvalidateEdge",
    "KvCas",
    "KvDeclareNamespace",
    "KvDelete",
    "KvPut",
    "Maintain",
    "MiningPipelineServe",
    "PruneByLifecycle",
    "Publish",
    "PublishEx",
    "ReclaimWorkItemResources",
    "Reconcile",
    "Reinforce",
    "ReleaseWorkItemResources",
    "RemoveEdge",
    "RemoveNode",
    "RemoveTriples",
    "Reparent",
    "RenewWorkItemLease",
    "ReserveWorkItemResources",
    "RunDatalogReasoning",
    "RunTemporalRules",
    "Rollback",
    "SetPose",
    "SqlSourceBatch",
    "SourceIngest",
    "EnrichDocument",
    "OntologySample",
    "ProposalRevise",
    "CompetencyCheck",
    "BundleImport",
    "SemanticEnrich",
    "MeetingSummaryCommit",
    "MeetingSummaryContext",
    "MeetingTranscriptRevision",
    "DocumentDelete",
    "VerifyIngestReadback",
    "DataPrepDeclare",
    "LineageIngest",
    "StartTrajectory",
    // EH-408/EH-409: always writes (one BatchUpdate of derived facts).
    "TelemetryDerive",
    // MEDULLA-UNIFIED-DATA-PLANE-R760.3: like `TelemetryDerive`.
    "IncidentRecordAnomaly",
    "IncidentCorrelate",
    "IncidentSetStatus",
    // MEDULLA-UNIFIED-DATA-PLANE-R762.3: like `TelemetryDerive`.
    "QualityRulePut",
    "ClassificationClaim",
    "Glossary",
    "Stewardship",
    "DashboardAsset",
    "RecordRelease",
    "RecordGateVerdict",
    "RecordDeployment",
    "DeployRecordPut",
    "GoalControl",
    "ConnectorRunRecord",
    "SourceConnectionControl",
    "SourceMappingControl",
    "GoalPut",
    "ProjectModeSet",
    "ProposalPut",
    "LandingPolicyPut",
    "FileDefect",
    "DeliveryOpen",
    "DeliveryFeedback",
    "DeliveryReport",
    "DeliveryStop",
    "DeliveryRetry",
    "DeliveryRespond",
    "SchemaRepairPropose",
    "SchemaRepairApprove",
    "TransitionDefect",
    "TriageDefect",
    "ProposalDecide",
    "ActionRegister",
    "ActionSubmit",
    // MEDULLA-FINANCE-PRIMITIVES-R004.3.2/R011.2.3/R018.5: gateway-routed record,
    // alert and factor writes.
    "FinanceRecordPut",
    "FinanceAlertRaise",
    "FinanceFactorRecord",
    "FinanceOrderStage",
    "FinanceOrderPromote",
    "NlQueryCorrect",
    // MEDULLA-CQ-ORCH-R705.6: the architecture import commits as one BatchUpdate.
    "ArchitectureModelImport",
    "ProcessCompile",
    "ProcessModelImport",
    "ProcessDocumentImport",
    // MEDULLA-SRC-AUTH-R012.6: the source sync commits as one BatchUpdate.
    "SourceSync",
    "ProcessModelDeploy",
    // MEDULLA-DURABLE-KERNEL-R700.3: a cleanup step commits as one BatchUpdate.
    "RetentionCleanupRun",
    // MEDULLA-SRC-AUTH-R801: a reviewed policy source binds as one node commit.
    "PolicySourceBind",
    // MEDULLA-BRANCH-MERGE-R001: one branch registry row.
    "CreateBranch",
    // MEDULLA-BRANCH-MERGE-R002: one branch-scoped mutation and its commit.
    "BranchWrite",
    // MEDULLA-BRANCH-MERGE-R003: the target head moves in the same owner file.
    "BranchMerge",
    // MEDULLA-SCM-R002: one source changeset and its commit.
    "SubmitChangeset",
    // MEDULLA-SCM-R010: one changeset and its commit per imported git commit.
    "ImportGitHistory",
    // MEDULLA-SCM-R009: a revert lands as one inverse changeset.
    "RevertChangeset",
    // MEDULLA-SCM-R013.4: a symbol edit lands as one source changeset.
    "SubmitSymbolEdit",
    // MEDULLA-SCM-R007: one path grant row.
    "SetPathGrant",
    // MEDULLA-FEDERATED-QUERY-R701.3: the artifact node and its refresh records.
    "LiveArtifactPut",
    "LiveArtifactRefresh",
    "StoredQueryPut",
    "ApproveEntityLink",
    "EncodeDocument",
    "StoredQueryCall",
    // MEDULLA-TYPED-PACKS-R805.1: data-product and access-request policy writes.
    "DataProductRegister",
    "AccessRequestOpen",
    "AccessRequestDecide",
    "SupersedeEdge",
    "SweepExpired",
    "SyncMemorySnapshot",
    "SyncMemorySnapshotStore",
    "UpdateResourceHost",
    "TouchNodes",
    "UnbindQueue",
    // MEDULLA-BRANCH-MERGE-R001: one branch registry row.
    "CreateBranch",
    // MEDULLA-BRANCH-MERGE-R002: one branch-scoped mutation and its commit.
    "BranchWrite",
    // MEDULLA-BRANCH-MERGE-R003: the target head moves in the same owner file.
    "BranchMerge",
    // MEDULLA-SCM-R002: one source changeset and its commit.
    "SubmitChangeset",
    // MEDULLA-SCM-R010: one changeset and its commit per imported git commit.
    "ImportGitHistory",
    // MEDULLA-SCM-R009: a revert lands as one inverse changeset.
    "RevertChangeset",
    // MEDULLA-SCM-R013.4: a symbol edit lands as one source changeset.
    "SubmitSymbolEdit",
    // MEDULLA-SCM-R007: one path grant row.
    "SetPathGrant",
    // MEDULLA-FEDERATED-QUERY-R701.3: the artifact node and its refresh records.
    "LiveArtifactPut",
    "LiveArtifactRefresh",
    "StoredQueryPut",
    "ApproveEntityLink",
    "EncodeDocument",
    "StoredQueryCall",
    // MEDULLA-TYPED-PACKS-R805.1: data-product and access-request policy writes.
    "DataProductRegister",
    "AccessRequestOpen",
    "AccessRequestDecide",
    // MEDULLA-FINANCE-PRIMITIVES: finance records, alerts and factor records.
    "FinanceRecordPut",
    "FinanceAlertRaise",
    "FinanceFactorRecord",
    "FinanceOrderStage",
    "FinanceOrderPromote",
    // MEDULLA-CQ-ORCH-R705.6: the architecture import commits as one BatchUpdate.
    "ArchitectureModelImport",
    "ProcessCompile",
    "ProcessModelImport",
    "ProcessDocumentImport",
    // MEDULLA-SRC-AUTH-R012.6: the source sync commits as one BatchUpdate.
    "SourceSync",
    "ProcessModelDeploy",
    // MEDULLA-DURABLE-KERNEL-R700.3: a cleanup step commits as one BatchUpdate.
    "RetentionCleanupRun",
    // MEDULLA-SRC-AUTH-R801: a reviewed policy source binds as one node commit.
    "PolicySourceBind",
    // requires_write's unconditional tail names each of these.
    "IndexHarnessSessionBatch",
    "FinanceReceiptTransition",
    "CredentialReceipt",
    "PutObservation",
    "StoredQueryRetire",
];

/// Mirrors `src/server/access.rs::requires_write`'s RUNTIME-CONDITIONAL set: the Mine*/
/// GraphLearn* families (`return *writeback;`) and the Sql/CypherQuery/GraphQl variants.
/// SQL and GraphQL are parsed here; Cypher carries a required declared mode which the
/// handler independently verifies against the native parser before execution.
/// `policy()`'s `mutates: true` for these is a conservative UPPER BOUND, not an equality --
/// the real answer depends on data the static table cannot see.
pub(crate) const ACCESS_RS_MUTATES_CONDITIONAL: &[&str] = &[
    // The decision, pack and outbox surfaces take the same runtime-conditional
    // shape as the four agent layers below: `requires_write` delegates to the
    // op's own `is_mutation()`, while the registry row carries the conservative
    // `mutates = true` upper bound.
    "Claims",
    // `requires_write_decision_surface` delegates to `LoopOp::is_mutation()`.
    "Loops",
    // MEDULLA-DECISION-ENGINE-R702.3: `Record` writes; `Nearest` and `Get` read.
    "CorrectionRecord",
    // MEDULLA-DECISION-ENGINE-R701.3: `Get` reads; `Ingest` and `MarkAddressed` write.
    "FailureIngest",
    // MEDULLA-DECISION-ENGINE-R708.3: `Get` and `List` read; `Raise` and `Resolve` write.
    "KnowledgeFlag",
    // MEDULLA-DECISION-ENGINE-R709.3: `Inputs` and `Metrics` read; `Propose` and `Status` write.
    "KnowledgeCuration",
    // MEDULLA-DECISION-ENGINE-R710.3: `Group` and `Get` read; `Report` and `Transition` write.
    "FrictionReport",
    // MEDULLA-DECISION-ENGINE-R713.3: `Ingest` writes; the other ops read.
    "SkillTelemetry",
    "ConnectorPack",
    "DecisionEval",
    "DecisionFit",
    // MEDULLA-DECISION-ENGINE-R707.3: `Get` reads; `Open`, `Plan` and `Close` write.
    "FeatureLedger",
    // MEDULLA-DECISION-ENGINE-R166.3: `Register` writes; `Read` is a graph read.
    "WorkflowRegistry",
    "AssistantProfile",
    "ObservationState",
    "HarnessEdit",
    "MemoryRemember",
    "Participant",
    // MEDULLA-FEDERATED-QUERY-R724: `put` writes; `list` is a graph read.
    "SchemaProjections",
    "DomainPack",
    // EH-345: record_discovery/set_override/clear_override write; list/lookup read.
    "FleetCatalog",
    "DecisionLog",
    // EH-346/EH-347: every op but `get` commits one immutable record.
    "PolicyEvolution",
    "EdgeIndex",
    "MutationOutbox",
    "WriteBack",
    // EH-280: only a scoped (branch-aware) batch commits its projection.
    "IndexRepository",
    // Publish/Retire write; Current/History/Status remain authenticated reads.
    // All four RF-ADR-008 agent-hierarchy layers have this shape: each
    // delegates `access::requires_write` to its own op's `is_mutation()`,
    // while the registry row carries the conservative `mutates = true` upper
    // bound. `AgentComponent`'s `Search` and `AgentTemplate`'s `Instantiate`
    // are reads for the same reason the `Current`/`History` arms are.
    "AgentComponent",
    "AgentGraph",
    "AgentLibrary",
    "AgentTemplate",
    // Claim and AddEdge write; Read is an authenticated snapshot.
    "ConceptLineage",
    "CypherQuery",
    "GraphLearnFit",
    "GraphLearnPredict",
    "GraphQl",
    "MineAnomaly",
    "MineAssociate",
    "MineCausalImpact",
    "MineClassifyPredict",
    "MineCluster",
    "MineCommunity",
    "MineEntityResolve",
    "MineForecast",
    "MineOntologyGap",
    "MineProcess",
    "MineReduce",
    "MineRetrievalQuality",
    "MineRiskPropagation",
    "MineRootCause",
    "MineSequence",
    "MineSubgraph",
    "MineText",
    "MiningPipelineTrain",
    "MiningPipelinePredict",
    // RF-019's S1-S6 queue: the same shape again, with six authz actions
    // instead of two. Its reads are the lease/status/manifest/catalog
    // inspections; everything that advances a durable stage row writes.
    "SemanticIndex",
    "Sql",
    #[cfg(feature = "modality-serving")]
    "ServedModality",
];

/// Mirrors `access.rs`'s ONE explicit-false special case: `MineClassifyFit` always returns
/// `false` from `requires_write` regardless of any field (it never writes back).
pub(crate) const ACCESS_RS_MUTATES_EXPLICIT_FALSE: &[&str] = &["MineClassifyFit"];

/// Mirrors `src/mutation_apply.rs::is_durable_mutation`'s GraphRedb-domain true set (the plain
/// node/edge/memory/scene/trajectory primitives + RDF triples + the writeback-true Mine*/
/// GraphLearn* variants that DO make the durable list).
pub(crate) const MUTATION_APPLY_DURABLE_GRAPHREDB: &[&str] = &[
    "AddEdge",
    "AddEmbedding",
    "AddNode",
    "AddSceneObject",
    "AddTriples",
    "AppendStep",
    "BatchUpdate",
    "BusHeartbeat",
    "BusRegister",
    "CancelWorkItem",
    "RecoverWorkItemLease",
    "DeleteRunCheckpoints",
    "CasWorkItemMetadata",
    "PublishCurrentPlan",
    "IssueHostStartGrant",
    "ApproveSourceQuery",
    "PublishRunCheckpoint",
    "MarkWorkItemEffectStarted",
    "RecordEffectReceipt",
    "SubmitAdmittedRequest",
    "IssueControlLease",
    "TransitionControlLease",
    "PolicyEvolutionStore",
    "GapUpsert",
    "GapTransition",
    "GapSettle",
    "WorkOfferPut",
    "RetireSealedRecord",
    // MEDULLA-FEDERATED-QUERY-R700.3: gateway-routed argument-map upsert; the
    // staged gateway commits the one atomic batch, replay re-runs it through
    // `durable_apply::apply_argument_map`.
    "ArgumentMapPut",
    "RetrievalFeedbackRecord",
    "DeclareEmbeddingSpace",
    "ClaimNext",
    "Batch",
    "ClaimWorkItem",
    "ClearGraph",
    "CompareAndSetNodeFields",
    "CommitWorkItemResult",
    "Consolidate",
    "CreateNodeIfAbsent",
    "CreateSummaryNode",
    "DecayMemories",
    "DecayNode",
    "DeferWorkItem",
    "DropNamedGraph",
    "EvictBelow",
    "GraphLearnFit",
    "GraphLearnPredict",
    "InvalidateEdge",
    "Maintain",
    "MineAnomaly",
    "MineAssociate",
    "MineCausalImpact",
    "MineClassifyPredict",
    "MineCluster",
    "MineCommunity",
    "MineEntityResolve",
    "MineForecast",
    "MineOntologyGap",
    "MineProcess",
    "MineReduce",
    "MineRetrievalQuality",
    "MineRiskPropagation",
    "MineRootCause",
    "MineSequence",
    "MineSubgraph",
    "MineText",
    "Reinforce",
    "RemoveEdge",
    "RemoveNode",
    "RemoveTriples",
    "Reparent",
    "RenewWorkItemLease",
    "SetPose",
    "StartTrajectory",
    "SupersedeEdge",
    "SyncMemorySnapshotStore",
    #[cfg(feature = "modality-serving")]
    "ServedModality",
];
// NOTE: `RegisterServer` (W2.5) is intentionally ABSENT from this list -- it self-translates
// into `Method::AddNode` (see `NATIVE_GRAPHREDB_DURABLE` below), so `AddNode` above already
// carries the real `mutation_apply::is_durable_mutation` classification for its effect.

/// GraphRedb operations that own a native transaction/status/outbox commit point
/// outside the per-method graph mutation-applier classifier.
pub(crate) const NATIVE_GRAPHREDB_DURABLE: &[&str] = &[
    // MEDULLA-FEDERATED-QUERY-R747.3: the stage holds the chunks and the commit is one staged
    // graph commit, a native commit point outside the per-method applier.
    "RdfStageChunk",
    "RdfStageCommit",
    "ApplyChangeEnvelope",
    // A draft becomes ApplyChangeEnvelope(s) at the request boundary, so it
    // carries their mutation, durability, audit and CDC effects.
    "ApplyChangeEnvelopeDraft",
    "ApplyChangeEnvelopeDrafts",
    "ApplyChangeEnvelopes",
    "ApplyLedger",
    "ApplyMultisigMutation",
    "ApplyMutation",
    // The tenant-scoped operation-audit append commits its own admitted group
    // directly against the graph's audit-chain and idempotency tables; it owns
    // no parallel entry in the generic graph mutation-applier classifier.
    "AuditAppend",
    // The tenant observer-log append commits its own row in the shard's observer-event table
    // (MEDULLA-IDENTITY-R023.16); it owns no entry in the generic graph mutation-applier
    // classifier.
    "ObserverAppend",
    "ClearLedger",
    "CompactNodesByType",
    "CreateGraph",
    "CypherQuery",
    "DecaySweep",
    "DeleteGraph",
    // MEDULLA-FINANCE-PRIMITIVES-R011.2.3: the alert door commits its event node
    // and its finance.events.v1 outbox fact as one batch at its own commit point.
    "FinanceAlertRaise",
    // MEDULLA-FINANCE-PRIMITIVES-R018.5: a factor record self-translates into the
    // one `Method::BatchUpdate`, which carries the durable effect.
    "FinanceFactorRecord",
    "FinanceOrderStage",
    "FinanceOrderPromote",
    // MEDULLA-CQ-ORCH-R705.6: the architecture import commits as one BatchUpdate.
    "ArchitectureModelImport",
    "ProcessCompile",
    "ProcessModelImport",
    "ProcessDocumentImport",
    // MEDULLA-SRC-AUTH-R012.6: the source sync commits as one BatchUpdate.
    "SourceSync",
    "ProcessModelDeploy",
    // MEDULLA-DURABLE-KERNEL-R700.3: a cleanup step commits as one BatchUpdate.
    "RetentionCleanupRun",
    // MEDULLA-SRC-AUTH-R801: a reviewed policy source binds as one node commit.
    "PolicySourceBind",
    // MEDULLA-FINANCE-PRIMITIVES-R004.3.2: an admitted record put self-translates
    // into `Method::AddNode`, which carries the durable effect.
    "FinanceRecordPut",
    // MEDULLA-DECISION-ENGINE-R166.3: a registration self-translates into the
    // one `Method::AddNode` upsert, which carries the durable effect.
    "WorkflowRegistry",
    "AssistantProfile",
    "ObservationState",
    "HarnessEdit",
    "MemoryRemember",
    "NlQueryCorrect",
    "Participant",
    // MEDULLA-FEDERATED-QUERY-R724: a boundary put self-translates into the one
    // `Method::AddNode` upsert, which carries the durable effect.
    "SchemaProjections",
    "DomainPack",
    "FromMsgpack",
    "GraphQl",
    "IcvConfigure",
    "IndexRepository",
    "GraphSchema",
    // Mining pipeline writes are committed by the dedicated pipeline handler,
    // not by mutation_apply's graph-core replay classifier.
    "MiningPipelinePredict",
    "MiningPipelineServe",
    "MiningPipelineTrain",
    "PruneByLifecycle",
    // RMDD-27: native GraphRedb reservation/host transactions bypass the
    // graph-core mutation applier and commit their resource indexes in the
    // MutationBatch transaction.
    "ReclaimWorkItemResources",
    "Reconcile",
    "ReleaseWorkItemResources",
    "ReserveWorkItemResources",
    // W2.5: self-translates into `Method::AddNode` (dispatch.rs) BEFORE any durable
    // commit -- exactly the "ApplyMultisigMutation -> ApplyMutation" shape above --
    // so its real durability is AddNode's own MUTATION_APPLY_DURABLE_GRAPHREDB entry.
    "RegisterServer",
    // EH-345: writes self-translate into `CreateNodeIfAbsent` /
    // `CompareAndSetNodeFields` against `__commons__`, the same lowering shape as
    // `RegisterServer` just above.
    "FleetCatalog",
    // EH-346/EH-347: each write self-translates into ONE `CreateNodeIfAbsent`
    // against the request graph, the same lowering shape as `FleetCatalog`.
    "PolicyEvolution",
    // MEDULLA-DURABLE-KERNEL-R085.4: the front door plans the sync and the router
    // commits the plan through the engine-internal `SyncMemorySnapshotStore`, which
    // carries the durable classification above.
    "SyncMemorySnapshot",
    "RunDatalogReasoning",
    "RunTemporalRules",
    // RF-ADR-009: SourceIngest prepares one governed ChangeEnvelope and calls
    // the existing ApplyChangeEnvelope authority. It owns no parallel graph
    // applier or native command; this inventory records that adapter lowering.
    "SourceIngest",
    "EnrichDocument",
    "OntologySample",
    "ProposalRevise",
    "CompetencyCheck",
    "BundleImport",
    "SemanticEnrich",
    "MeetingSummaryCommit",
    "MeetingSummaryContext",
    "MeetingTranscriptRevision",
    "DocumentDelete",
    "VerifyIngestReadback",
    "DataPrepDeclare",
    "LineageIngest",
    // EH-408/EH-409: derived facts self-translate into ONE `BatchUpdate`
    // against the request graph, the same lowering shape as `FleetCatalog`.
    "TelemetryDerive",
    // MEDULLA-UNIFIED-DATA-PLANE-R760.3: like `TelemetryDerive`.
    "IncidentRecordAnomaly",
    "IncidentCorrelate",
    "IncidentSetStatus",
    // MEDULLA-UNIFIED-DATA-PLANE-R762.3: like `TelemetryDerive`.
    "QualityRulePut",
    "ClassificationClaim",
    "Glossary",
    "Stewardship",
    "DashboardAsset",
    "RecordRelease",
    "RecordGateVerdict",
    "RecordDeployment",
    "DeployRecordPut",
    "GoalControl",
    "ConnectorRunRecord",
    "SourceConnectionControl",
    "SourceMappingControl",
    "GoalPut",
    "ProjectModeSet",
    "ProposalPut",
    "LandingPolicyPut",
    "FileDefect",
    "DeliveryOpen",
    "DeliveryFeedback",
    "DeliveryReport",
    "DeliveryStop",
    "DeliveryRetry",
    "DeliveryRespond",
    "SchemaRepairPropose",
    "SchemaRepairApprove",
    "TransitionDefect",
    "TriageDefect",
    "ProposalDecide",
    "ActionRegister",
    "ActionSubmit",
    // MEDULLA-FEDERATED-QUERY-R701.3/R701.5: put and refresh commit the artifact
    // node and its refresh record over the query gateway's staged graph, the same
    // native commit point as `Sql`, `CypherQuery` and `GraphQl`.
    "LiveArtifactPut",
    "LiveArtifactRefresh",
    "StoredQueryPut",
    "ApproveEntityLink",
    "EncodeDocument",
    "StoredQueryCall",
    "Sql",
    // EH-351: create/refresh/drop commit the edge-index registration and its
    // generations in the tenant SQL catalog natively, as `Sql` DDL does.
    "EdgeIndex",
    "TouchNodes",
    "UpdateResourceHost",
    "MintWorkItemClaimCapability",
    "VerifyWorkItemClaimCapability",
    "ReserveDevelopmentLane",
    "RenewDevelopmentLane",
    "ObserveDevelopmentLane",
    "FinishDevelopmentLane",
    "CleanupDevelopmentLane",
    "UpdateDevelopmentLaneQuota",
    "KgDelegate",
    "SubmitWorkItem",
    "SubmitWorkItems",
    "AcquireCapacity",
    "RenewCapacity",
    "ReleaseCapacity",
    "StartCapacity",
    "RevokeCapacity",
    "ReclaimExpiredCapacity",
    "UpdateCapacityCell",
    "ThrottleCapacityCell",
    // Gateway-routed planners: the handler plans one BatchUpdate (or one native MutationBatch) whose
    // commit carries the durable, audit and CDC effects; the policy row classifies them by that
    // effect, as it does for BundleImport.
    "CorrectionRecord",
    "FailureIngest",
    "KnowledgeFlag",
    "KnowledgeCuration",
    "FrictionReport",
    "SkillTelemetry",
    // The real classifier names each of these directly (kernel audit control_lines, cdc dispatch).
    "IndexHarnessSessionBatch",
    "FinanceReceiptTransition",
    "CredentialReceipt",
    "PutObservation",
    "StoredQueryRetire",
];

/// Mirrors `src/mutation_apply.rs::is_durable_mutation`'s message-broker/stream true set.
pub(crate) const MUTATION_APPLY_DURABLE_OUTBOX: &[&str] = &[
    "BindQueue",
    "BrokerAck",
    "BrokerAckTag",
    "BrokerConsume",
    "BrokerNackTag",
    "BrokerReject",
    "BrokerRenewTag",
    "DeclareExchange",
    "DeclareQueue",
    "DeleteExchange",
    "Publish",
    "PublishConfirmed",
    "PublishEx",
    "PublishIdempotent",
    "StreamCommitOffset",
    "StreamDeclare",
    "StreamPublish",
    "StreamTrim",
    "SweepExpired",
    "UnbindQueue",
];

/// Mirrors `src/audit.rs::audit_line`'s explicit match (everything else falls to its
/// `_ => return None` catch-all, i.e. NOT chained into the tamper-evident hash log).
///
/// L3/MEDULLA-P0-6: originally just the 2 (later 7, after MEDULLA-P0-2) node/edge CRUD
/// primitives -- `audit_line` is now EXHAUSTIVE over every `GraphRedb`- and
/// `Outbox`-domain durable mutation (every durable mutation actually reaches
/// `redb_store::append_audit_entry` via `record`/`record_durable` ->
/// `commit_ops`/`commit_crossmodal`, gateway-routed or not), so this mirror grows
/// with the durable surface and is compared exactly below.
pub(crate) const AUDIT_RS_AUDITED: &[&str] = &[
    // MEDULLA-FEDERATED-QUERY-R747.3: the staged bulk RDF write names its audit lines.
    "RdfStageChunk",
    "RdfStageCommit",
    "AddEdge",
    "AddEmbedding",
    "AddNode",
    "AddSceneObject",
    "AddTriples",
    "AppendStep",
    // MEDULLA-FEDERATED-QUERY-R700.3: gateway-routed argument-map upsert.
    "ArgumentMapPut",
    "RetrievalFeedbackRecord",
    "DeclareEmbeddingSpace",
    "ApplyChangeEnvelope",
    // A draft becomes ApplyChangeEnvelope(s) at the request boundary, so it
    // carries their mutation, durability, audit and CDC effects.
    "ApplyChangeEnvelopeDraft",
    "ApplyChangeEnvelopeDrafts",
    "ApplyChangeEnvelopes",
    "ApplyLedger",
    "ApplyMultisigMutation",
    "ApplyMutation",
    "BatchUpdate",
    "BindQueue",
    "BrokerAck",
    "BrokerAckTag",
    "BrokerConsume",
    "BrokerNackTag",
    "BrokerReject",
    "BrokerRenewTag",
    "BusHeartbeat",
    "BusRegister",
    "CancelWorkItem",
    "RecoverWorkItemLease",
    "DeleteRunCheckpoints",
    "CasWorkItemMetadata",
    "PublishCurrentPlan",
    "IssueHostStartGrant",
    "ApproveSourceQuery",
    "PublishRunCheckpoint",
    "MarkWorkItemEffectStarted",
    "RecordEffectReceipt",
    "SubmitAdmittedRequest",
    "IssueControlLease",
    "TransitionControlLease",
    "PolicyEvolutionStore",
    "GapUpsert",
    "GapTransition",
    "GapSettle",
    "WorkOfferPut",
    "RetireSealedRecord",
    "ClaimNext",
    "Batch",
    "ClaimWorkItem",
    "KgDelegate",
    "SubmitWorkItem",
    "SubmitWorkItems",
    "AcquireCapacity",
    "RenewCapacity",
    "ReleaseCapacity",
    "StartCapacity",
    "RevokeCapacity",
    "ReclaimExpiredCapacity",
    "UpdateCapacityCell",
    "ThrottleCapacityCell",
    "ClearGraph",
    "ClearLedger",
    "CompactNodesByType",
    "CompareAndSetNodeFields",
    "CommitWorkItemResult",
    "Consolidate",
    "CreateNodeIfAbsent",
    "CreateSummaryNode",
    "CypherQuery",
    "DecayMemories",
    "DecayNode",
    "DeferWorkItem",
    "DeclareExchange",
    "DeclareQueue",
    "DeleteExchange",
    "DropNamedGraph",
    "EvictBelow",
    "ExportSqliteFile",
    "FromMsgpack",
    "GraphLearnFit",
    "GraphLearnPredict",
    "GraphQl",
    "IcvConfigure",
    "IndexRepository",
    "GraphSchema",
    "ImportSqliteFile",
    "InvalidateEdge",
    "Maintain",
    "MineAnomaly",
    "MineAssociate",
    "MineCausalImpact",
    "MineClassifyPredict",
    "MineCluster",
    "MineCommunity",
    "MineEntityResolve",
    "MineForecast",
    "MineOntologyGap",
    "MineProcess",
    "MineReduce",
    "MineRetrievalQuality",
    "MineRiskPropagation",
    "MineRootCause",
    "MineSequence",
    "MineSubgraph",
    "MineText",
    "MiningPipelinePredict",
    "MiningPipelineServe",
    "MiningPipelineTrain",
    "Publish",
    "PublishConfirmed",
    "PublishEx",
    "PublishIdempotent",
    "ReclaimWorkItemResources",
    "Reconcile",
    "ReleaseWorkItemResources",
    "Reinforce",
    "RegisterServer",
    // EH-345: defense-in-depth marker; the real lines are the lowered primitives'.
    "FleetCatalog",
    // EH-346/EH-347: defense-in-depth marker, like `FleetCatalog`.
    "PolicyEvolution",
    // EH-404: defense-in-depth marker; the durable record is the elevation
    // ledger's own hash-chained audit trail in the rbac.redb policy image.
    "RbacElevation",
    // EH-408/EH-409: defense-in-depth marker, like `FleetCatalog`.
    "TelemetryDerive",
    // MEDULLA-UNIFIED-DATA-PLANE-R760.3: like `TelemetryDerive`.
    "IncidentRecordAnomaly",
    "IncidentCorrelate",
    "IncidentSetStatus",
    // MEDULLA-UNIFIED-DATA-PLANE-R762.3: like `TelemetryDerive`.
    "QualityRulePut",
    "ClassificationClaim",
    "Glossary",
    "Stewardship",
    "DashboardAsset",
    "RecordRelease",
    "RecordGateVerdict",
    "RecordDeployment",
    "DeployRecordPut",
    "GoalControl",
    "ConnectorRunRecord",
    "SourceConnectionControl",
    "SourceMappingControl",
    "GoalPut",
    "ProjectModeSet",
    "ProposalPut",
    "LandingPolicyPut",
    "FileDefect",
    "DeliveryOpen",
    "DeliveryFeedback",
    "DeliveryReport",
    "DeliveryStop",
    "DeliveryRetry",
    "DeliveryRespond",
    "SchemaRepairPropose",
    "SchemaRepairApprove",
    "TransitionDefect",
    "TriageDefect",
    "ProposalDecide",
    "ActionRegister",
    "ActionSubmit",
    // Gateway-routed writes that commit as the one AddNode upsert or one
    // BatchUpdate (MEDULLA-DECISION-ENGINE-R166.3, MEDULLA-FINANCE-PRIMITIVES-R004.3.2,
    // R011.2.3, R018.5, MEDULLA-FEDERATED-QUERY-R724); markers like `FleetCatalog`.
    "WorkflowRegistry",
    "AssistantProfile",
    "ObservationState",
    "HarnessEdit",
    "MemoryRemember",
    "NlQueryCorrect",
    "Participant",
    "FinanceRecordPut",
    "FinanceAlertRaise",
    "FinanceFactorRecord",
    "FinanceOrderStage",
    "FinanceOrderPromote",
    // MEDULLA-CQ-ORCH-R705.6: the architecture import commits as one BatchUpdate.
    "ArchitectureModelImport",
    "ProcessCompile",
    "ProcessModelImport",
    "ProcessDocumentImport",
    // MEDULLA-SRC-AUTH-R012.6: the source sync commits as one BatchUpdate.
    "SourceSync",
    "ProcessModelDeploy",
    // MEDULLA-DURABLE-KERNEL-R700.3: a cleanup step commits as one BatchUpdate.
    "RetentionCleanupRun",
    // MEDULLA-SRC-AUTH-R801: a reviewed policy source binds as one node commit.
    "PolicySourceBind",
    "SchemaProjections",
    "DomainPack",
    // MEDULLA-FEDERATED-QUERY-R701.3/R701.5: committed over the query gateway's
    // staged graph, the same audited commit point as `Sql`.
    "LiveArtifactPut",
    "LiveArtifactRefresh",
    "StoredQueryPut",
    "ApproveEntityLink",
    "EncodeDocument",
    "StoredQueryCall",
    // MEDULLA-TYPED-PACKS-R805.1: the rbac.redb policy store's hash-chained
    // audit trail records the write, like `RbacElevation`.
    "DataProductRegister",
    "AccessRequestOpen",
    "AccessRequestDecide",
    // Defense-in-depth markers; the durable record is the identity store's
    // hash-chained audit trail, written in the same rbac.redb image as the
    // change it records.
    "Identity",
    // EH-560: marker; the durable record is the governed ledger's trail.
    "GovernedChange",
    "RbacAdmin",
    "RegisterIdentity",
    "RemoveEdge",
    "RemoveNode",
    "RemoveTriples",
    "Reparent",
    "RenewWorkItemLease",
    "ReserveWorkItemResources",
    "RunDatalogReasoning",
    "RunTemporalRules",
    "SourceIngest",
    "EnrichDocument",
    "OntologySample",
    "ProposalRevise",
    "CompetencyCheck",
    "BundleImport",
    "SemanticEnrich",
    "MeetingSummaryCommit",
    "MeetingSummaryContext",
    "MeetingTranscriptRevision",
    "DocumentDelete",
    "VerifyIngestReadback",
    "DataPrepDeclare",
    "LineageIngest",
    "SetPose",
    "Sql",
    "SqlSourceBatch",
    "StartTrajectory",
    "StreamCommitOffset",
    "StreamDeclare",
    "StreamPublish",
    "StreamTrim",
    "SupersedeEdge",
    "SweepExpired",
    "SyncMemorySnapshot",
    "SyncMemorySnapshotStore",
    "UnbindQueue",
    "UpdateResourceHost",
    "ReserveDevelopmentLane",
    "RenewDevelopmentLane",
    "ObserveDevelopmentLane",
    "FinishDevelopmentLane",
    "CleanupDevelopmentLane",
    "UpdateDevelopmentLaneQuota",
    "WriteBack",
    #[cfg(feature = "modality-serving")]
    "ServedModality",
    // Served KV mutations (MEDULLA-DURABLE-KERNEL-R102).
    "KvCas",
    "KvDeclareNamespace",
    "KvDelete",
    "KvPut",
    // `record_write_audit_line`: record writes that commit their own rows.
    "WorkflowRegistry",
    "AssistantProfile",
    "ObservationState",
    "HarnessEdit",
    "MemoryRemember",
    "NlQueryCorrect",
    "Participant",
    "SchemaProjections",
    "DomainPack",
    "FinanceRecordPut",
    "FinanceAlertRaise",
    "FinanceFactorRecord",
    "FinanceOrderStage",
    "FinanceOrderPromote",
    // MEDULLA-CQ-ORCH-R705.6: the architecture import commits as one BatchUpdate.
    "ArchitectureModelImport",
    "ProcessCompile",
    "ProcessModelImport",
    "ProcessDocumentImport",
    // MEDULLA-SRC-AUTH-R012.6: the source sync commits as one BatchUpdate.
    "SourceSync",
    "ProcessModelDeploy",
    // MEDULLA-DURABLE-KERNEL-R700.3: a cleanup step commits as one BatchUpdate.
    "RetentionCleanupRun",
    // MEDULLA-SRC-AUTH-R801: a reviewed policy source binds as one node commit.
    "PolicySourceBind",
    "LiveArtifactPut",
    "LiveArtifactRefresh",
    "StoredQueryPut",
    "ApproveEntityLink",
    "EncodeDocument",
    "StoredQueryCall",
    "DataProductRegister",
    "AccessRequestOpen",
    "AccessRequestDecide",
    // Gateway-routed planners: the handler plans one BatchUpdate (or one native MutationBatch) whose
    // commit carries the durable, audit and CDC effects; the policy row classifies them by that
    // effect, as it does for BundleImport.
    "CorrectionRecord",
    "FailureIngest",
    "KnowledgeFlag",
    "KnowledgeCuration",
    "FrictionReport",
    "SkillTelemetry",
    // The real classifier names each of these directly (kernel audit control_lines, cdc dispatch).
    "IndexHarnessSessionBatch",
    "FinanceReceiptTransition",
    "CredentialReceipt",
    "PutObservation",
    "StoredQueryRetire",
    "Profile",
];

/// Mirrors `src/server/cdc.rs::emit_for_method`'s explicit match (everything else falls to
/// its `_ => {}` catch-all, i.e. emits NO Change-Data-Capture event).
/// Native resource rows are controller-plane capacity/accounting state, not
/// GraphCore node/edge state; their typed results/status and audit lines are the
/// reconciliation surfaces, so `emits_cdc: false` is deliberate.
pub(crate) const CDC_RS_EMITS_CDC: &[&str] = &[
    // MEDULLA-FEDERATED-QUERY-R747.3: the staged commit emits the whole-graph marker event.
    "RdfStageCommit",
    "AddEdge",
    "AddNode",
    "ApplyChangeEnvelope",
    // A draft becomes ApplyChangeEnvelope(s) at the request boundary, so it
    // carries their mutation, durability, audit and CDC effects.
    "ApplyChangeEnvelopeDraft",
    "ApplyChangeEnvelopeDrafts",
    "ApplyChangeEnvelopes",
    "ApplyLedger",
    "ApplyMultisigMutation",
    "ApplyMutation",
    "ClearGraph",
    "ClearLedger",
    "CompactNodesByType",
    "CompareAndSetNodeFields",
    "CreateNodeIfAbsent",
    "FromMsgpack",
    "IcvConfigure",
    "IndexRepository",
    "GraphSchema",
    "Reconcile",
    "RegisterServer",
    // EH-345: defense-in-depth marker, like `RegisterServer`.
    "FleetCatalog",
    // EH-346/EH-347: defense-in-depth marker, like `FleetCatalog`.
    "PolicyEvolution",
    // EH-408/EH-409: defense-in-depth marker, like `FleetCatalog`.
    "TelemetryDerive",
    // MEDULLA-UNIFIED-DATA-PLANE-R760.3: like `TelemetryDerive`.
    "IncidentRecordAnomaly",
    "IncidentCorrelate",
    "IncidentSetStatus",
    // MEDULLA-UNIFIED-DATA-PLANE-R762.3: like `TelemetryDerive`.
    "QualityRulePut",
    "ClassificationClaim",
    "Glossary",
    "Stewardship",
    "DashboardAsset",
    "RecordRelease",
    "RecordGateVerdict",
    "RecordDeployment",
    "DeployRecordPut",
    "GoalControl",
    "ConnectorRunRecord",
    "SourceConnectionControl",
    "SourceMappingControl",
    "GoalPut",
    "ProjectModeSet",
    "ProposalPut",
    "LandingPolicyPut",
    "FileDefect",
    "DeliveryOpen",
    "DeliveryFeedback",
    "DeliveryReport",
    "DeliveryStop",
    "DeliveryRetry",
    "DeliveryRespond",
    "SchemaRepairPropose",
    "SchemaRepairApprove",
    "TransitionDefect",
    "TriageDefect",
    "ProposalDecide",
    "ActionRegister",
    "ActionSubmit",
    // The AddNode / BatchUpdate lowering emits the change event, like `FleetCatalog`
    // (MEDULLA-DECISION-ENGINE-R166.3, MEDULLA-FINANCE-PRIMITIVES-R004.3.2, R011.2.3,
    // R018.5, MEDULLA-FEDERATED-QUERY-R724).
    "WorkflowRegistry",
    "AssistantProfile",
    "ObservationState",
    "HarnessEdit",
    "MemoryRemember",
    "NlQueryCorrect",
    "Participant",
    "FinanceRecordPut",
    "FinanceAlertRaise",
    "FinanceFactorRecord",
    "FinanceOrderStage",
    "FinanceOrderPromote",
    // MEDULLA-CQ-ORCH-R705.6: the architecture import commits as one BatchUpdate.
    "ArchitectureModelImport",
    "ProcessCompile",
    "ProcessModelImport",
    "ProcessDocumentImport",
    // MEDULLA-SRC-AUTH-R012.6: the source sync commits as one BatchUpdate.
    "SourceSync",
    "ProcessModelDeploy",
    // MEDULLA-DURABLE-KERNEL-R700.3: a cleanup step commits as one BatchUpdate.
    "RetentionCleanupRun",
    // MEDULLA-SRC-AUTH-R801: a reviewed policy source binds as one node commit.
    "PolicySourceBind",
    "SchemaProjections",
    "DomainPack",
    "RemoveEdge",
    "RemoveNode",
    "RunDatalogReasoning",
    "RunTemporalRules",
    "SourceIngest",
    "EnrichDocument",
    "OntologySample",
    "ProposalRevise",
    "CompetencyCheck",
    "BundleImport",
    "SemanticEnrich",
    "MeetingSummaryCommit",
    "MeetingSummaryContext",
    "MeetingTranscriptRevision",
    "DocumentDelete",
    "VerifyIngestReadback",
    "DataPrepDeclare",
    "LineageIngest",
    #[cfg(feature = "modality-serving")]
    "ServedModality",
    // `record_write_marker_event_id`: defense-in-depth markers.
    "WorkflowRegistry",
    "AssistantProfile",
    "ObservationState",
    "HarnessEdit",
    "MemoryRemember",
    "NlQueryCorrect",
    "Participant",
    "SchemaProjections",
    "DomainPack",
    "FinanceRecordPut",
    "FinanceAlertRaise",
    "FinanceFactorRecord",
    "FinanceOrderStage",
    "FinanceOrderPromote",
    // MEDULLA-CQ-ORCH-R705.6: the architecture import commits as one BatchUpdate.
    "ArchitectureModelImport",
    "ProcessCompile",
    "ProcessModelImport",
    "ProcessDocumentImport",
    // MEDULLA-SRC-AUTH-R012.6: the source sync commits as one BatchUpdate.
    "SourceSync",
    "ProcessModelDeploy",
    // MEDULLA-DURABLE-KERNEL-R700.3: a cleanup step commits as one BatchUpdate.
    "RetentionCleanupRun",
    // MEDULLA-SRC-AUTH-R801: a reviewed policy source binds as one node commit.
    "PolicySourceBind",
    // Gateway-routed planners: the handler plans one BatchUpdate (or one native MutationBatch) whose
    // commit carries the durable, audit and CDC effects; the policy row classifies them by that
    // effect, as it does for BundleImport.
    "CorrectionRecord",
    "FailureIngest",
    "KnowledgeFlag",
    "KnowledgeCuration",
    "FrictionReport",
    "SkillTelemetry",
    // The real classifier names each of these directly (kernel audit control_lines, cdc dispatch).
    "IndexHarnessSessionBatch",
    "FinanceReceiptTransition",
    "CredentialReceipt",
    "PutObservation",
];

// ── KNOWN_DIVERGENCE ────────────────────────────────────────────────────────────────
//
