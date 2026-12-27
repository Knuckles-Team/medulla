//! Declared results of the `ingestion` contract domain.

#[cfg(feature = "modality-serving")]
use super::Dynamic;
use medulla_catalog_source_types::embedding_promotion::StageReceipt;
use medulla_catalog_types::incident::{IncidentRecord, IncidentRelatedClaim, IncidentWriteReceipt};
use medulla_index_types::{
    semantic_index::SemanticBinding, semantic_index::SemanticBindingPage,
    semantic_index::SemanticIndexResponse, semantic_index::SemanticSqlSourceManifest,
    semantic_index::SemanticStageIntent, semantic_index::SemanticStageLeasePage,
    semantic_index::SemanticStageTransition,
};
use medulla_ingestion_types::{
    ingestion_wire::IndexResult, ingestion_wire::ParseResult,
    ingestion_wire::ScreenObservationResult,
};
#[cfg(feature = "asr-native")]
use medulla_query_types::asr_wire::AsrTranscription;
#[cfg(feature = "quantum")]
use medulla_query_types::quantum::{
    QuantumExpectationResult, QuantumQaoaResult, QuantumRankResult,
};
use medulla_query_types::telemetry_derive::TelemetryDeriveReceipt;
use medulla_query_types::wire::DiscoverResult;
use medulla_source_types_machine::source_document::SourceIngestionOutcome;
use medulla_source_types_machine::source_ingestion::SourceIngestStatus as SourceIngestStatusBody;
#[cfg(feature = "modality-serving")]
mod modality;
mod semantic;
#[cfg(feature = "viz")]
mod viz;

#[cfg(feature = "modality-serving")]
pub use modality::{
    ServedModalityApplyDisposition, ServedModalityApplyOutcome,
    ServedModalityAuthority as ServedModalityAuthorityResult,
    ServedModalityCapabilities as ServedModalityCapabilitiesResult, ServedModalityClassification,
    ServedModalityEvent, ServedModalityEventKind, ServedModalityStats as ServedModalityStatsResult,
    ServedModalityTombstoneCollection,
};
pub use semantic::{
    SemanticMutationReceipt, SemanticOutboxStatus, SemanticSqlSourcePageAdmission,
    SemanticSqlSourceReconciliationAdmission,
};
#[cfg(feature = "viz")]
pub use viz::{
    VizCapabilityEntry, VizCapabilityMatrix as VizCapabilityMatrixResult, VizPayloadRef,
    VizProvenanceRecord, VizRenderResponse, VizViewResult,
};

method_results! {
    visit_ingestion;
    ParseFile(ParseFile) => Json<ParseResult>;
    // One parse result per input file, in input order.
    ParseFiles(ParseFiles) => Json<Vec<ParseResult>>;
    IndexRepository(IndexRepository) => Json<IndexResult>;
    ObserveScreen(ObserveScreen) => Json<ScreenObservationResult>;
    AddEmbedding(AddEmbedding) => Text<String>;
    // MEDULLA-FEDERATED-QUERY-R039.1.7: the declared space digest.
    DeclareEmbeddingSpace(DeclareEmbeddingSpace) => Text<String>;
    // MEDULLA-FEDERATED-QUERY-R039.1.8: the declaration and the rows that wait for a vector.
    EmbeddingSpaceGet(EmbeddingSpaceGet) => Json<medulla_index_types::embedding::EmbeddingSpaceReport>;
    SourceIngest(SourceIngest) => Raw<SourceIngestionOutcome>;
    SourceIngestStatus(SourceIngestStatus) => Raw<SourceIngestStatusBody>;
    // MEDULLA-REPO-INGEST-R006.1: the daily paper target over :StageReceipt nodes.
    IngestThroughputWindow(MeasureIngestThroughput) => Raw<medulla_types::ingest_throughput::ThroughputWindow>;
    // MEDULLA-REPO-INGEST-R002.100: the independent readback receipt.
    VerifyIngestReadback(VerifyIngestReadback) => Raw<medulla_ingestion_types::ingest_readback::ReadbackReceipt>;
    // MEDULLA-UNIFIED-DATA-PLANE-R651.7: chunk, vector and provenance counts.
    EnrichDocument(EnrichDocument) => Raw<medulla_source_types_machine::source_ingestion::web_document::EnrichDocumentReceipt>;
    // MEDULLA-DECISION-ENGINE-R614.3: what one scheduled enrichment wrote.
    SemanticEnrich(SemanticEnrich) => Raw<medulla_types::semantic_enrichment::SemanticEnrichReceipt>;
    // MEDULLA-MEDIA-VOCAB-R001.101.3 / .4 / .5: meeting transcript surface.
    MeetingTranscriptRevision(MeetingTranscriptRevision) => Raw<medulla_source_types_machine::meeting_transcript::MeetingTranscriptRevisionReceipt>;
    MeetingSummaryContext(MeetingSummaryContext) => Raw<medulla_source_types_machine::meeting_transcript::MeetingSummaryContext>;
    MeetingSummaryCommit(MeetingSummaryCommit) => Raw<medulla_source_types_machine::meeting_transcript::MeetingSummaryCommitReceipt>;
    // MEDULLA-MEDIA-VOCAB-R001.101.7: the transcript events after a cursor, and one stored summary.
    MeetingTranscriptRead(MeetingTranscriptRead) => Raw<medulla_source_types_machine::meeting_transcript::MeetingTranscriptReadAnswer>;
    MeetingSummaryGet(MeetingSummaryGet) => Raw<medulla_source_types_machine::meeting_transcript::MeetingSummaryGetAnswer>;
    // MEDULLA-IDENTITY-R753: the node a recorded credential receipt is stored under.
    CredentialReceipt(CredentialReceipt) => Raw<medulla_identity_core_types_relations::credential_receipt::CredentialReceiptRecorded>;
    // MEDULLA-INGEST-WORKER-R001.1007/.1008: what one declaration did, and the stored declaration.
    DataPrepDeclare(DataPrepDeclare) => Raw<medulla_ingestion_types::data_prep_declaration::DataPrepDeclareReceipt>;
    DataPrepDeclarationRead(DataPrepDeclarationRead) => Raw<medulla_ingestion_types::data_prep_declaration::DataPrepDeclarationView>;
    // MEDULLA-INGEST-WORKER-R003.17.1: the stored transcript page and the stored quarantine evidence.
    TranscriptRead(TranscriptRead) => Raw<medulla_source_types_machine::source_transcript::TranscriptReadView>;
    QuarantineRead(QuarantineRead) => Raw<medulla_source_types_machine::source_document::QuarantineReadView>;
    // MEDULLA-INGEST-WORKER-R913.1: the ontology slice of one extraction unit.
    OntologySlice(OntologySlice) => Raw<medulla_ingestion_types::ingestion_wire::OntologySlice>;
    // MEDULLA-INGEST-WORKER-R002.11 to R002.13: the sample, the revision receipt and the verdicts.
    OntologySample(OntologySample) => Raw<medulla_ingestion_types::ontology_sample::OntologySample>;
    ProposalRevise(ProposalRevise) => Raw<medulla_ingestion_types::ontology_proposal::ProposalRevisionReceipt>;
    CompetencyCheck(CompetencyCheck) => Raw<medulla_ingestion_types::competency_check::CompetencyCheckReport>;
    // MEDULLA-INGEST-WORKER-R921.7: the explanation of one fact.
    ExplainFact(ExplainFact) => Raw<medulla_query_types::fact_explanation::FactExplanation>;
    // MEDULLA-UNIFIED-DATA-PLANE-R651.3/.5: what one committed cascade deleted.
    DocumentDelete(DocumentDelete) => Raw<medulla_query_types::document_ops::DocumentDeleteReceipt>;
    // EH-408 / EH-409: counts plus the id of every fact node written.
    TelemetryDerive(TelemetryDerive) => Raw<TelemetryDeriveReceipt>;
    // MEDULLA-ORCH-VOCAB-R804: the tenant's latest stored metric values by name.
    GetTelemetrySnapshot(GetTelemetrySnapshot) => Json<std::collections::BTreeMap<String, f64>>;
    // MEDULLA-UNIFIED-DATA-PLANE-R701.3: drift scores, capability cohorts and consolidation proposals.
    StandardsDrift(StandardsDrift) => Raw<medulla_source_types::standards_drift::StandardsDriftResult>;
    // MEDULLA-UNIFIED-DATA-PLANE-R760.3: the served incident authority.
    IncidentRecordAnomaly(IncidentRecordAnomaly) => Raw<IncidentWriteReceipt>;
    IncidentCorrelate(IncidentCorrelate) => Raw<IncidentWriteReceipt>;
    IncidentEvidence(IncidentEvidence) => Raw<IncidentRecord>;
    IncidentRelatedClaims(IncidentRelatedClaims) => Raw<Vec<IncidentRelatedClaim>>;
    IncidentSetStatus(IncidentSetStatus) => Raw<IncidentWriteReceipt>;
    // MEDULLA-UNIFIED-DATA-PLANE-R762.3: the stored rule, its node and its state.
    QualityRulePut(QualityRulePut) => Raw<medulla_catalog_source_types::quality::QualityRuleReceipt>;
    // MEDULLA-TYPED-PACKS-R652.3: the claim and the claims it proposed downstream.
    ClassificationClaim(ClassificationClaim) => Raw<medulla_identity_types::classification::ClassificationClaimResult>;
    // MEDULLA-TYPED-PACKS-R801.3: every glossary op answers one receipt.
    GlossaryPutScheme(Glossary / "put_scheme") => Raw<medulla_catalog_source_types::glossary::GlossaryReceipt>;
    GlossaryPutTerm(Glossary / "put_term") => Raw<medulla_catalog_source_types::glossary::GlossaryReceipt>;
    GlossaryTransition(Glossary / "transition") => Raw<medulla_catalog_source_types::glossary::GlossaryReceipt>;
    GlossaryBind(Glossary / "bind") => Raw<medulla_catalog_source_types::glossary::GlossaryReceipt>;
    GlossaryProposeDescription(Glossary / "propose_description") => Raw<medulla_catalog_source_types::glossary::GlossaryReceipt>;
    GlossaryReviewDescription(Glossary / "review_description") => Raw<medulla_catalog_source_types::glossary::GlossaryReceipt>;
    // MEDULLA-TYPED-PACKS-R802.3: every stewardship op answers one receipt.
    StewardshipAssign(Stewardship / "assign") => Raw<medulla_catalog_source_types::stewardship::StewardshipReceipt>;
    StewardshipRevoke(Stewardship / "revoke") => Raw<medulla_catalog_source_types::stewardship::StewardshipReceipt>;
    StewardshipOpenChangeRequest(Stewardship / "open_change_request") => Raw<medulla_catalog_source_types::stewardship::StewardshipReceipt>;
    StewardshipReview(Stewardship / "review") => Raw<medulla_catalog_source_types::stewardship::StewardshipReceipt>;
    StewardshipApply(Stewardship / "apply") => Raw<medulla_catalog_source_types::stewardship::StewardshipReceipt>;
    StewardshipCertify(Stewardship / "certify") => Raw<medulla_catalog_source_types::stewardship::StewardshipReceipt>;
    StewardshipMarkCritical(Stewardship / "mark_critical") => Raw<medulla_catalog_source_types::stewardship::StewardshipReceipt>;
    // MEDULLA-TYPED-PACKS-R109.3: every dashboard op answers one receipt.
    DashboardAssetSave(DashboardAsset / "save") => Raw<medulla_types_contract::dashboard::DashboardReceipt>;
    DashboardAssetShare(DashboardAsset / "share") => Raw<medulla_types_contract::dashboard::DashboardReceipt>;
    DashboardAssetGrant(DashboardAsset / "grant") => Raw<medulla_types_contract::dashboard::DashboardReceipt>;
    DashboardAssetRevoke(DashboardAsset / "revoke") => Raw<medulla_types_contract::dashboard::DashboardReceipt>;
    DashboardAssetDelete(DashboardAsset / "delete") => Raw<medulla_types_contract::dashboard::DashboardReceipt>;
    DashboardAssetRestore(DashboardAsset / "restore") => Raw<medulla_types_contract::dashboard::DashboardReceipt>;
    DashboardAssetGet(DashboardAsset / "get") => Raw<medulla_types_contract::dashboard::DashboardReceipt>;
    StewardshipSetTrustFlag(Stewardship / "set_trust_flag") => Raw<medulla_catalog_source_types::stewardship::StewardshipReceipt>;
    // MEDULLA-SDLC-R002.3: the release and deployment records.
    RecordRelease(RecordRelease) => Raw<medulla_source_types::lifecycle::ReleaseReceipt>;
    // MEDULLA-SCM-R008: the gate verdict record.
    RecordGateVerdict(RecordGateVerdict) => Raw<medulla_source_types::gate_verdict::GateVerdictReceipt>;
    RecordDeployment(RecordDeployment) => Raw<medulla_source_types::lifecycle::DeploymentReceipt>;
    // MEDULLA-SDLC-R002.7, R002.8: the deploy record write and its two reads.
    DeployRecordPut(DeployRecordPut) => Raw<medulla_source_types::deploy_record::DeployRecordReceipt>;
    DeployRecordGet(DeployRecordGet) => Raw<medulla_source_types::deploy_record::DeployRecord>;
    DeployRecordList(DeployRecordList) => Raw<medulla_source_types::deploy_record::DeployRecordPage>;
    // MEDULLA-BUSINESS-OPS-R004: the approval gate question.
    ApprovalGateResolve(ApprovalGateResolve) => Raw<medulla_source_types::approval_gate::ApprovalGateAnswer>;
    // MEDULLA-DECISION-ENGINE-R901: the agent goal reads and control.
    GoalList(GoalList) => Raw<medulla_source_types::agent_goal::GoalPage>;
    GoalIterations(GoalIterations) => Raw<medulla_source_types::agent_goal::GoalIterations>;
    GoalControl(GoalControl) => Raw<medulla_source_types::agent_goal::GoalControlReceipt>;
    // MEDULLA-UNIFIED-DATA-PLANE-R790: the connector run list and report.
    ConnectorRuns(ConnectorRuns) => Raw<medulla_source_types::connector_run::ConnectorRunPage>;
    ConnectorRunRecord(ConnectorRunRecord) => Raw<medulla_source_types::connector_run::ConnectorRunReceipt>;
    ConnectorRunGet(ConnectorRunGet) => Raw<medulla_source_types::connector_run::ConnectorRun>;
    // MEDULLA-UNIFIED-DATA-PLANE-R791: the source connection and mapping reads and controls.
    SourceConnectionGet(SourceConnectionGet) => Raw<medulla_source_types::source_connection::SourceConnection>;
    SourceConnectionList(SourceConnectionList) => Raw<medulla_source_types::source_connection::SourceConnectionPage>;
    SourceConnectionControl(SourceConnectionControl) => Raw<medulla_source_types::source_connection::SourceConnectionReceipt>;
    SourceMappingGet(SourceMappingGet) => Raw<medulla_source_types::source_connection::SourceMapping>;
    SourceMappingControl(SourceMappingControl) => Raw<medulla_source_types::source_connection::SourceMappingOutcome>;
    // MEDULLA-SDLC-R017.1: the goal record.
    GoalPut(GoalPut) => Raw<medulla_source_types::lifecycle::GoalReceipt>;
    // MEDULLA-SDLC-R017.3: the proposal record.
    ProposalPut(ProposalPut) => Raw<medulla_source_types::lifecycle::ProposalReceipt>;
    // MEDULLA-SDLC-R017.6: the proposal review list and decision.
    LifecycleTrace(LifecycleTrace) => Raw<medulla_source_types::lifecycle::LifecycleTraceAnswer>;
    DeliveryOpen(DeliveryOpen) => Raw<medulla_source_types::delivery::DeliveryOpenAnswer>;
    DeliveryFeedback(DeliveryFeedback) => Raw<medulla_source_types::delivery::DeliveryFeedbackReceipt>;
    DeliveryReport(DeliveryReport) => Raw<medulla_source_types::delivery::DeliveryAnswer>;
    DeliveryStop(DeliveryStop) => Raw<medulla_source_types::delivery::DeliveryAnswer>;
    DeliveryRetry(DeliveryRetry) => Raw<medulla_source_types::delivery::DeliveryAnswer>;
    DeliveryRespond(DeliveryRespond) => Raw<medulla_source_types::delivery::DeliveryAnswer>;
    // MEDULLA-SDLC-R004.3: the defect triage.
    TriageDefect(TriageDefect) => Raw<medulla_decision_statistical_types::decision::defect_triage::TriageDefectReceipt>;
    DeliveryStatus(DeliveryStatus) => Raw<medulla_source_types::delivery::DeliveryAnswer>;
    DeliveryList(DeliveryList) => Raw<medulla_source_types::delivery::DeliveryListAnswer>;
    SchemaDriftList(SchemaDriftList) => Raw<medulla_source_types_machine::schema_drift_methods::SchemaDriftListAnswer>;
    SchemaDriftGet(SchemaDriftGet) => Raw<medulla_source_types_machine::schema_drift_methods::DriftRecordView>;
    SchemaRepairPropose(SchemaRepairPropose) => Raw<medulla_source_types_machine::schema_drift_methods::SchemaRepairPreview>;
    SchemaRepairApprove(SchemaRepairApprove) => Raw<medulla_source_types_machine::schema_drift_methods::SchemaRepairApproved>;
    SpecStatus(SpecStatus) => Raw<medulla_source_types::lifecycle::SpecStatusAnswer>;
    SpecQuestion(SpecQuestion) => Raw<medulla_source_types::spec_question::SpecQuestionAnswer>;
    ProposalList(ProposalList) => Raw<medulla_source_types::lifecycle::ProposalListAnswer>;
    PutObservation(PutObservation) => Raw<medulla_work_types_orchestration::orchestration::visual_observation::VisualObservationReceipt>;
    LandingPolicyPut(LandingPolicyPut) => Raw<medulla_source_types::gate_verdict::LandingPolicyReceipt>;
    FileDefect(FileDefect) => Raw<medulla_source_types::lifecycle::FileDefectReceipt>;
    TransitionDefect(TransitionDefect) => Raw<medulla_source_types::lifecycle::TransitionDefectReceipt>;
    GetDefect(GetDefect) => Raw<medulla_source_types::lifecycle::GetDefectReceipt>;
    ProposalDecide(ProposalDecide) => Raw<medulla_source_types::lifecycle::ProposalDecideReceipt>;
    // MEDULLA-SDLC-R012.8: the project mode record.
    ProjectModeSet(ProjectModeSet) => Raw<medulla_source_types::lifecycle::ProjectModeReceipt>;
    // MEDULLA-SDLC-R012.9: the typed project mode read.
    ProjectModeGet(ProjectModeGet) => Raw<medulla_source_types::lifecycle::ProjectModeRecord>;
    // MEDULLA-IDENTITY-R740: the layered configuration read.
    ConfigLayers(ConfigLayers) => Raw<medulla_source_types::config_layers::ConfigLayersAnswer>;
    // MEDULLA-UNIFIED-DATA-PLANE-R702.3: edge, quarantine and replay counts.
    LineageIngest(LineageIngest) => Raw<medulla_catalog_source_types::lineage::LineageIngestReceipt>;
    // `(node_id, weighted_similarity)` pairs, best first.
    SemanticSearch(SemanticSearch) => Raw<Vec<(String, f32)>>;
    Discover(Discover) => Json<DiscoverResult>;
    SemanticIndexAdmitBinding(SemanticIndex / "admit_binding") => Raw<SemanticMutationReceipt>;
    SemanticIndexRefreshBinding(SemanticIndex / "refresh_binding") => Raw<SemanticMutationReceipt>;
    SemanticIndexTransitionBinding(SemanticIndex / "transition_binding") => Raw<SemanticMutationReceipt>;
    SemanticIndexDropBinding(SemanticIndex / "drop_binding") => Raw<SemanticMutationReceipt>;
    SemanticIndexInstallModelConfig(SemanticIndex / "install_model_config") => Raw<bool>;
    SemanticIndexAdmitSourceRecord(SemanticIndex / "admit_source_record") => Raw<SemanticMutationReceipt>;
    SemanticIndexAdmitSourcePage(SemanticIndex / "admit_source_page") => Raw<SemanticSqlSourcePageAdmission>;
    SemanticIndexAdmitSourceReconcile(SemanticIndex / "admit_source_reconcile") => Raw<SemanticSqlSourceReconciliationAdmission>;
    SemanticIndexAdmitSourceReplacement(SemanticIndex / "admit_source_replacement") => Raw<SemanticMutationReceipt>;
    SemanticIndexSubscribeStageConsumer(SemanticIndex / "subscribe_stage_consumer") => Raw<bool>;
    SemanticIndexClaimStageLeases(SemanticIndex / "claim_stage_leases") => Raw<SemanticStageLeasePage>;
    SemanticIndexValidateStageLease(SemanticIndex / "validate_stage_lease") => Raw<SemanticStageIntent>;
    SemanticIndexStageStatus(SemanticIndex / "stage_status") => Raw<SemanticOutboxStatus>;
    SemanticIndexCompleteStage(SemanticIndex / "complete_stage") => Raw<SemanticMutationReceipt>;
    SemanticIndexCompleteGenerationStage(SemanticIndex / "complete_generation_stage") => Raw<SemanticMutationReceipt>;
    SemanticIndexCompleteSqlSourceStage(SemanticIndex / "complete_sql_source_stage") => Raw<SemanticMutationReceipt>;
    SemanticIndexReplayCompletedSqlSourceStage(SemanticIndex / "replay_completed_sql_source_stage") => Raw<Option<(SemanticStageTransition, SemanticMutationReceipt)>>;
    SemanticIndexRecordProbeMeasurement(SemanticIndex / "record_probe_measurement") => Raw<StageReceipt>;
    SemanticIndexReleaseStageLease(SemanticIndex / "release_stage_lease") => Raw<bool>;
    SemanticIndexGetBindingRequest(SemanticIndex / "get_binding_request") => Raw<SemanticIndexResponse>;
    SemanticIndexBinding(SemanticIndex / "binding") => Raw<Option<SemanticBinding>>;
    SemanticIndexSqlSourceManifest(SemanticIndex / "sql_source_manifest") => Raw<Option<SemanticSqlSourceManifest>>;
    SemanticIndexListBindings(SemanticIndex / "list_bindings") => Raw<SemanticBindingPage>;
    SemanticIndexLiveGeneration(SemanticIndex / "live_generation") => Raw<Option<u64>>;
    #[cfg(feature = "modality-serving")]
    ServedModalityAuthority(ServedModality / "authority") => Raw<ServedModalityAuthorityResult>;
    #[cfg(feature = "modality-serving")]
    ServedModalityIngest(ServedModality / "ingest") => Raw<ServedModalityApplyOutcome>;
    #[cfg(feature = "modality-serving")]
    ServedModalityIngestStream(ServedModality / "ingest_stream") => Raw<Vec<ServedModalityApplyOutcome>>;
    #[cfg(feature = "modality-serving")]
    ServedModalityQuery(ServedModality / "query") => Raw<Dynamic> dynamic RequestedModality;
    #[cfg(feature = "modality-serving")]
    ServedModalityNativeQuery(ServedModality / "native_query") => Raw<Dynamic> dynamic RequestedModality;
    #[cfg(feature = "modality-serving")]
    ServedModalityDelete(ServedModality / "delete") => Raw<ServedModalityApplyOutcome>;
    #[cfg(feature = "modality-serving")]
    ServedModalityMoveToCold(ServedModality / "move_to_cold") => Raw<ServedModalityApplyOutcome>;
    #[cfg(feature = "modality-serving")]
    ServedModalityRestore(ServedModality / "restore") => Raw<ServedModalityApplyOutcome>;
    #[cfg(feature = "modality-serving")]
    ServedModalityEvents(ServedModality / "events") => Raw<Vec<ServedModalityEvent>>;
    #[cfg(feature = "modality-serving")]
    ServedModalityStats(ServedModality / "stats") => Raw<ServedModalityStatsResult>;
    #[cfg(feature = "modality-serving")]
    ServedModalityCollectTombstones(ServedModality / "collect_tombstones") => Json<ServedModalityTombstoneCollection>;
    #[cfg(feature = "modality-serving")]
    ServedModalityCapabilities(ServedModality / "capabilities") => Json<ServedModalityCapabilitiesResult>;
    #[cfg(feature = "viz")]
    VizRender(Viz / "Render") => Raw<VizRenderResponse>;
    #[cfg(feature = "viz")]
    VizCapabilityMatrix(Viz / "CapabilityMatrix") => Raw<VizCapabilityMatrixResult>;
    #[cfg(feature = "viz")]
    VizRenderProvenance(Viz / "RenderProvenance") => Raw<Option<VizProvenanceRecord>>;
    #[cfg(feature = "quantum")]
    QuantumRank(Quantum / "rank") => Json<QuantumRankResult>;
    #[cfg(feature = "quantum")]
    QuantumOptimizeQaoa(Quantum / "optimize_qaoa") => Json<QuantumQaoaResult>;
    #[cfg(feature = "quantum")]
    QuantumExpectation(Quantum / "expectation") => Json<QuantumExpectationResult>;
    #[cfg(feature = "asr-native")]
    AsrTranscribeFile(Asr / "TranscribeFile") => Json<AsrTranscription>;
}
