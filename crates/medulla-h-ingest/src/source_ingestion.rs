//! RF-ADR-009 native raw-source ingestion preparation.
//!
//! This module owns CaptureRaw -> AdmitRaw -> ValidateBatch -> MapBatch.  The
//! existing ChangeEnvelope commit authority owns the final IngestBatch step, so
//! there is one graph mutation path and one cursor compare-and-swap authority.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_source_types_machine::{
    source_document::{
        DocumentIngestError, QuarantineReason, QuarantineReceipt, ReplayDisposition,
        SourceIngestionOutcome,
    },
    source_ingestion::SourceCheckpoint,
    source_ingestion::SourceEntityRef,
    source_ingestion::SourceIngestionDisposition,
    source_ingestion::SourceIngestionReceipt,
    source_ingestion::SourceMappingKind,
    source_ingestion::SourceWithdrawal,
};
use medulla_source_types_machine::{
    source_ingestion::RawAdmissionReceipt, source_ingestion::RawRelationshipAdmissionReceipt,
    source_ingestion::SourceIngestionMode, source_ingestion::SourceIngestionRequest,
    source_ingestion::SourceMappingReceipt, source_ingestion::SourceRelationshipTombstoneReceipt,
    source_ingestion::SourceTombstoneReceipt,
};
use medulla_types_contract::contract::Digest256;

#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
#[cfg(all(feature = "blob", feature = "redb"))]
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

#[cfg(all(feature = "redb", feature = "blob"))]
use crate::paper_ingest;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_h_ingest_source::source_ingestion::{
    action_record, bookmark, containers, drift_gate, facts, governance, permissions, row_version,
    skill_document,
};
use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;
#[cfg(all(feature = "redb", feature = "blob"))]
pub mod documents;
#[cfg(all(feature = "redb", feature = "blob"))]
mod media_derivation;
pub mod spec_projection;
#[cfg(all(
    feature = "redb",
    feature = "blob",
    feature = "query",
    feature = "modality-serving"
))]
pub struct PrepareContext<'a> {
    pub state: &'a Arc<RwLock<ServerState>>,
    pub request_id: u64,
    pub graph_name: &'a str,
    pub tenant_scope: &'a str,
    pub verified: &'a VerifiedRequestContext,
    pub graph_version: u64,
    pub placement_epoch: u64,
    pub fencing_token: Option<u64>,
    /// The graph's schema sources, read by the drift gate (R714) for the
    /// `approved:<stream>` contracts in force.
    pub schema_sources: Arc<medulla_graph_schema_sources::GraphSchemaSources>,
    /// The request graph's core, read for the approved quality rules and open incidents an
    /// outside quality score is judged against (MEDULLA-UNIFIED-DATA-PLANE-R762.8).
    pub core: Arc<medulla_graph_core::graph::GraphCore>,
    /// The `rdfs:subClassOf` closure the graph's reasoner already holds, class to every
    /// superclass (MEDULLA-INGEST-WORKER-R701.9). `None` when the graph is not opted in to the
    /// reasoning cascade; the grounding cache then reads the closure of its own ontology.
    pub subclass_closure: Option<Arc<BTreeMap<String, BTreeSet<String>>>>,
}
// The fields are read only by the durable terminal-receipt builder (redb + blob).
#[cfg_attr(not(all(feature = "redb", feature = "blob")), allow(dead_code))]
pub struct PreparedSourceIngestion {
    pub envelope: medulla_protocol_types::change_envelope::ChangeEnvelope,
    batch_digest: Digest256,
    mode: SourceIngestionMode,
    mappings: Vec<SourceMappingReceipt>,
    raw_admissions: Vec<RawAdmissionReceipt>,
    relationship_raw_admissions: Vec<RawRelationshipAdmissionReceipt>,
    tombstones: Vec<SourceTombstoneReceipt>,
    relationship_tombstones: Vec<SourceRelationshipTombstoneReceipt>,
    accepted_checkpoint: medulla_source_types_machine::source_ingestion::SourceCheckpoint,
    live_set_digest: Option<Digest256>,
    relationship_live_set_digest: Option<Digest256>,
    affected_count: u64,
    relationship_count: u64,
    tombstoned_count: u64,
    relationship_tombstoned_count: u64,
    governance: medulla_ingestion_types::source_governance::GovernanceReport,
    /// Row-version evidence stored, superseded and refused by this batch
    /// (MEDULLA-INGEST-WORKER-R901.5).
    row_versions: medulla_ingestion_types::source_governance::RowVersionReport,
    /// Near-duplicate documents linked by this batch (MEDULLA-INGEST-WORKER-R702.4).
    documents: medulla_source_types_machine::source_document::DocumentReport,
    /// The visual units the batch's documents list for the worker (MEDULLA-INGEST-WORKER-R922.3).
    visual: Vec<medulla_source_types_machine::source_document::DocumentVisualUnits>,
    /// Papers this batch refused (MEDULLA-MEDIA-VOCAB-R002.5.5).
    papers: medulla_types_contract::paper_ingest::PaperReport,
    /// Per-unit outcomes and links of a `facts` batch (R701.5, R701.7); empty for every
    /// other kind.
    facts: medulla_ingestion_types::extracted_fact::FactReport,
    /// The nodes whose entailments the receipt counts after the commit (R921.6).
    entailment_focus: Vec<String>,
    /// The chunks of the documents this batch stored as originals, each `chunk:<document id>:<ordinal>`
    /// (MEDULLA-INGEST-WORKER-R921.4); empty for every other kind.
    new_chunks: Vec<String>,
    /// Counts of an `access` batch (R902.5); `None` for every other kind.
    access: Option<medulla_ingestion_types::source_governance::AccessReport>,
    /// Evidence of an `enumeration` batch (R903.5); `None` for every other kind.
    reconcile: Option<medulla_ingestion_types::source_governance::ReconcileReport>,
    /// Evidence of a `containers` batch (R904.5); `None` for every other kind.
    containers: Option<medulla_ingestion_types::source_governance::ContainerReport>,
    /// Evidence of a `transcripts` batch (R003.17); `None` for every other kind.
    transcript: Option<medulla_source_types_machine::source_transcript::TranscriptReceipt>,
    /// What the batch did to each ontology class, keyed by label (MEDULLA-INGEST-WORKER-R606.5).
    class_reports: BTreeMap<String, medulla_types::ingest_materialize::IngestBatchReport>,
    committed_graph_version: u64,
    /// Set when the batch is quarantined instead of accepted: the envelope then
    /// stores restricted evidence only (MEDULLA-INGEST-WORKER-R003.10.1) and
    /// `finish` answers with this receipt (R003.11).
    quarantine: Option<medulla_source_types_machine::source_document::QuarantineReceipt>,
    /// Drift of each approved stream of the batch (R714); empty on a replay.
    drift: Vec<medulla_source_types_machine::source_ingestion::StreamDrift>,
    /// The column values that entered the embedding set and the columns that
    /// did not (R079.4, R079.6); replayed from the committed receipt.
    embedding_set: medulla_h_ingest_repository::ingestion_admission::EmbeddingSet,
}
impl PreparedSourceIngestion {
    /// The embedding set `prepare` built from the admitted columns
    /// (MEDULLA-DECISION-ENGINE-R079.6).
    pub fn embedding_set(&self) -> &medulla_h_ingest_repository::ingestion_admission::EmbeddingSet {
        &self.embedding_set
    }
}
impl PreparedSourceIngestion {
    /// Records, relationships and permission updates this batch changes.
    pub fn affected_count(&self) -> u64 {
        self.affected_count
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
pub async fn status(
    request_id: u64,
    graph_name: &str,
    tenant_scope: &str,
    verified: &VerifiedRequestContext,
    persistence: &Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    request: medulla_source_types_machine::source_ingestion::SourceIngestStatusRequest,
) -> Response {
    if !verified.allows_method("source:ingest", false) {
        return Response::err(
            request_id,
            "ACCESS_DENIED: source ingestion status requires source:ingest",
        );
    }
    let marker_id = match source_marker_id_for(tenant_scope, &request.connector, &request.stream) {
        Ok(marker_id) => marker_id,
        Err(error) => return Response::err(request_id, error),
    };
    let marker = match persistence
        .read_node(&medulla_kernel::persist::sanitize(graph_name), &marker_id)
        .await
        .and_then(|bytes| {
            bytes
                .map(|bytes| {
                    rmp_serde::from_slice::<SourceLiveSetMarker>(&bytes)
                        .map_err(|error| format!("SOURCE_INGESTION_STATUS_INVALID: {error}"))
                })
                .transpose()
        }) {
        Ok(marker) => marker,
        Err(error) => return Response::err(request_id, error),
    };
    let body = if let Some(marker) = marker {
        medulla_source_types_machine::source_ingestion::SourceIngestStatus {
            connector: request.connector,
            stream: request.stream,
            content_hash: marker.checkpoint.content_hash,
            accepted_checkpoint: Some(marker.checkpoint),
            accepted_checkpoint_digest: Some(marker.checkpoint_digest),
            live_set_digest: marker.live_set_digest,
            relationship_live_set_digest: marker.relationship_live_set_digest,
            last_batch_digest: Some(marker.batch_digest),
            last_receipt_id: Some(marker.receipt_id),
            committed_graph_version: Some(marker.committed_graph_version),
        }
    } else {
        medulla_source_types_machine::source_ingestion::SourceIngestStatus {
            connector: request.connector.clone(),
            stream: request.stream.clone(),
            accepted_checkpoint: None,
            accepted_checkpoint_digest: None,
            content_hash: None,
            live_set_digest: None,
            relationship_live_set_digest: None,
            last_batch_digest: None,
            last_receipt_id: None,
            committed_graph_version: None,
        }
    };
    Response::ok(
        request_id,
        ResultPayload::of::<
            medulla_protocol_types_result_contract::result_contract::ingestion::SourceIngestStatus,
        >(body),
    )
}
#[cfg(not(all(feature = "redb", feature = "blob")))]
pub async fn status(
    request_id: u64,
    _graph_name: &str,
    _tenant_scope: &str,
    _verified: &VerifiedRequestContext,
    _persistence: &Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    _request: medulla_source_types_machine::source_ingestion::SourceIngestStatusRequest,
) -> Response {
    Response::err(
        request_id,
        "SOURCE_INGESTION_UNAVAILABLE: status requires redb and blob support",
    )
}
/// The conversation a transcripts batch carries: a build without redb and blob support
/// ingests no batch, so it has none (MEDULLA-DECISION-ENGINE-R617.3).
#[cfg(not(all(feature = "redb", feature = "blob")))]
pub fn conversation_of(
    _tenant: &str,
    _request: &SourceIngestionRequest,
) -> Result<Option<medulla_work_types::memory::ConversationRecord>, String> {
    Ok(None)
}
#[cfg(not(all(feature = "redb", feature = "blob")))]
pub async fn prepare(
    _ctx: PrepareContext<'_>,
    _request: SourceIngestionRequest,
) -> Result<PreparedSourceIngestion, String> {
    Err(
        "SOURCE_INGESTION_UNAVAILABLE: native source ingestion requires redb and blob support"
            .into(),
    )
}
/// `prepare` dispatches on the batch kind: `Records` has the record admission path,
/// `Access` and `Groups` the permission path (MEDULLA-INGEST-WORKER-R902.3), `Containers`
/// the container path (MEDULLA-INGEST-WORKER-R904.3); the other kinds have no admission
/// path until their owning rows add one.
#[cfg(all(feature = "redb", feature = "blob"))]
fn admit_kind(
    kind: medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind,
) -> Result<(), String> {
    use medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind;
    match kind {
        SourceBatchKind::Records
        | SourceBatchKind::Access
        | SourceBatchKind::Groups
        | SourceBatchKind::Containers
        | SourceBatchKind::Proposals
        | SourceBatchKind::Facts
        | SourceBatchKind::SkillDocuments
        | SourceBatchKind::Transcripts
        | SourceBatchKind::ActionRecords
        | SourceBatchKind::DerivedFragments => Ok(()),
        SourceBatchKind::Enumeration => {
            if cfg!(all(
                feature = "redb",
                feature = "blob",
                feature = "query",
                feature = "modality-serving"
            )) {
                Ok(())
            } else {
                Err(format!(
                    "{}: batch kind {kind:?} has no admission path",
                    medulla_types_contract::contract::ServerErrorCode::SourceBatchKindUnavailable
                        .as_str()
                ))
            }
        }
    }
}
/// The node label of a mapped ontology class: its local name (after the last `#`, `/` or `:`),
/// NFC-normalized, with every character outside `[A-Za-z0-9_]` replaced by `_`
/// (MEDULLA-INGEST-WORKER-R606.2).
pub fn normalize_label(ontology_class: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let local = ontology_class
        .rsplit(['#', '/', ':'])
        .next()
        .filter(|local| !local.is_empty())
        .unwrap_or(ontology_class);
    local
        .nfc()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}
/// The three provenance stamps every materialized node and edge carries
/// (MEDULLA-INGEST-WORKER-R606.2): `source_system` is the connector id, `source_id` the record
/// or relation id, `ingest_time_ms` the engine clock at prepare.
pub fn stamp_record(
    properties: &mut serde_json::Map<String, serde_json::Value>,
    stamp: &medulla_types::ingest_materialize::MaterializeStamp,
) {
    properties.insert("source_system".into(), stamp.source_system.clone().into());
    properties.insert("source_id".into(), stamp.source_id.clone().into());
    properties.insert("ingest_time_ms".into(), stamp.ingest_time_ms.into());
}
/// A batch names its source system: every record's `provenance.connector` is the batch's
/// connector. A blank id cannot be built (`ResourceId` refuses it at decode), so the engine-side
/// failure is a record that names no source system of this batch. The whole batch is refused,
/// before any mapping is resolved and before anything is written (MEDULLA-INGEST-WORKER-R606.4).
#[cfg(all(feature = "redb", feature = "blob"))]
fn require_provenance(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
) -> Result<(), String> {
    match batch
        .records
        .as_slice()
        .iter()
        .find(|record| record.provenance.connector != batch.connector)
    {
        Some(record) => Err(format!(
            "{}: record {} carries no provenance.connector of connector {}",
            medulla_types_contract::contract::ServerErrorCode::MaterializeNoProvenance.as_str(),
            record.record_id,
            batch.connector.as_str()
        )),
        None => Ok(()),
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
pub async fn prepare(
    ctx: PrepareContext<'_>,
    request: SourceIngestionRequest,
) -> Result<PreparedSourceIngestion, String> {
    authorize_ingestion(&ctx)?;
    let batch = request.as_batch();
    admit_kind(batch.kind)?;
    require_provenance(batch)?;
    if matches!(
        batch.kind,
        medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind::Access
            | medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind::Groups
            | medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind::Containers
            | medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind::Proposals
            | medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind::Facts
            | medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind::SkillDocuments
            | medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind::Transcripts
            | medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind::ActionRecords
            | medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind::DerivedFragments
            | medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind::Enumeration
    ) {
        return prepare_extension_batch(ctx, &request).await;
    }
    let batch_digest = request.batch_digest()?;
    let batch_id = format!("source-ingest:{}", batch_digest.to_hex());
    let authority = CarrierAuthority::from_verified(ctx.verified)?;
    let persistence = load_persistence(&ctx).await?;
    let graph_fname = medulla_kernel::persist::sanitize(ctx.graph_name);
    if let Some(record) = persistence
        .read_change_envelope(&graph_fname, &batch_id)
        .await?
    {
        return prepared_replay(ctx, batch, batch_digest, record.envelope);
    }
    let detailed = drift_gate::check_detailed(
        &ctx.schema_sources,
        batch.records.as_slice(),
        medulla_server_api_knob_config::knob_config::knobs().drift_sample_max as usize,
    )?;
    let drift: Vec<medulla_source_types_machine::source_ingestion::StreamDrift> =
        detailed.iter().map(|(stream, _)| stream.clone()).collect();
    // A delivery that breaks an approved contract under the quarantine policy applies no
    // record: one dead-letter item with digests only is parked, the checkpoint does not
    // advance and the answer is SCHEMA_DRIFT_QUARANTINED (MEDULLA-TYPED-PACKS-R715).
    let quarantined: Vec<&medulla_source_types_machine::source_ingestion::StreamDrift> = drift
        .iter()
        .filter(|stream| {
            stream.report.action
                == medulla_catalog_types::graph_schema::drift::DriftAction::Quarantined
        })
        .collect();
    if !quarantined.is_empty() {
        let detail = quarantined
            .iter()
            .map(|stream| {
                format!(
                    "stream {} shape {} against contract {}",
                    stream.stream.as_str(),
                    stream.report.shape_digest,
                    stream.report.approved_digest
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        let error = DocumentIngestError::SchemaDrift(detail.clone());
        let dead_letter = medulla_ingestion_types::ingest_capabilities::DeadLetterItem {
            schema_version:
                medulla_ingestion_types::ingest_capabilities::INGEST_CAPABILITIES_SCHEMA_VERSION,
            item_id: batch_id.clone(),
            queue: "source-ingestion".to_string(),
            reason: "schema_drift".to_string(),
            attempts: 1,
            last_error: format!("SCHEMA_DRIFT_QUARANTINED: {detail}"),
            parked_at_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
            payload_digest: batch_digest,
        };
        let dead_letter = serde_json::to_value(&dead_letter).map_err(|e| e.to_string())?;
        // The shape of each quarantined stream is kept beside its report: field names and
        // JSON types only, so the repair candidate can be derived without any record.
        let evidence = medulla_source_types_machine::schema_drift_methods::DriftEvidenceRecord {
            connector: batch.connector.clone(),
            streams: detailed
                .iter()
                .filter(|(stream, _)| {
                    stream.report.action
                        == medulla_catalog_types::graph_schema::drift::DriftAction::Quarantined
                })
                .map(|(stream, shape)| {
                    medulla_source_types_machine::schema_drift_methods::DriftEvidence {
                        stream: stream.stream.clone(),
                        report: stream.report.clone(),
                        shape: shape.clone(),
                    }
                })
                .collect(),
        };
        let evidence = serde_json::to_value(&evidence).map_err(|e| e.to_string())?;
        let mut prepared = prepare_quarantine(
            &ctx,
            batch,
            batch_digest,
            &batch_id,
            persistence.as_ref(),
            &graph_fname,
            &error,
            0,
            Some(dead_letter),
            Some(evidence),
        )
        .await?;
        prepared.drift = drift;
        return Ok(prepared);
    }
    let resources = load_resources(&ctx).await?;
    authorize_empty_reconciliation(&ctx, batch)?;
    let resolved = resolve_mappings(&ctx, batch, &resources)?;
    // Instances populate only against admitted proposals (MEDULLA-INGEST-WORKER-R002.7).
    proposals::gate_proposal_classes(persistence.as_ref(), &graph_fname, &resolved).await?;
    // Document-class records normalize against the one mapping snapshot, before any
    // reconciliation or admission (MEDULLA-INGEST-WORKER-R003.9).
    let layout = documents::lsh_layout()?;
    let classes = documents::document_classes(&ctx.schema_sources)?;
    // The readers run in the engine: the registry is built once per batch, over the knobs,
    // and a blob reads only for the verified owner (MEDULLA-INGEST-WORKER-R700.3).
    let knobs = medulla_server_api_knob_config::knob_config::knobs();
    let reader_limits = medulla_document::readers::ReaderLimits::new(
        knobs.ingest_reader_max_bytes as usize,
        knobs.ingest_reader_parallelism as usize,
    )
    .map_err(|error| error.to_string())?;
    let readers = medulla_document::readers::text_registry(reader_limits)
        .map_err(|error| error.to_string())?;
    let blob_store = std::sync::Arc::clone(&resources.blob.store);
    let owner_scope = authority.owner_scope().to_string();
    let read_blob = |content_ref: &str| {
        medulla_server_blob::blob::engine_bodies::read_owned_blob(
            blob_store.as_ref(),
            &owner_scope,
            content_ref,
            reader_limits.max_bytes(),
        )
    };
    let normalized = documents::normalize_documents(
        ctx.tenant_scope,
        batch,
        &resolved,
        &classes,
        &documents::NormalizeEnv {
            atom_max_tokens: medulla_server_api_knob_config::knob_config::knobs()
                .ingest_atom_max_tokens as usize,
            layout: &layout,
            readers: &readers,
            read_blob: &read_blob,
        },
    );
    // A document that does not normalize quarantines the whole batch: restricted
    // evidence commits, no projection and no checkpoint advance
    // (MEDULLA-INGEST-WORKER-R003.10.1).
    let normalized = match normalized {
        Ok(normalized) => normalized,
        Err(error) => {
            return prepare_quarantine(
                &ctx,
                batch,
                batch_digest,
                &batch_id,
                persistence.as_ref(),
                &graph_fname,
                &error,
                resolved.entry_revision.unwrap_or(0),
                None,
                None,
            )
            .await;
        }
    };
    // Near duplicates are decided here, before any record is admitted and before atom storage
    // (MEDULLA-INGEST-WORKER-R702.3).
    let bucket_ids = documents::candidate_bucket_ids(ctx.tenant_scope, &layout, &normalized)?;
    let candidates = read_lsh_candidates(
        persistence.as_ref(),
        &graph_fname,
        &bucket_ids,
        layout.signature_len(),
    )
    .await?;
    let dedup = documents::dedup_documents(
        ctx.tenant_scope,
        &layout,
        normalized,
        &candidates,
        medulla_server_api_knob_config::knob_config::knobs().ingest_lsh_jaccard_threshold,
        ctx.graph_version.saturating_add(1),
    )?;
    let (atoms_emitted, atoms_refused) = documents::atom_counts(&dedup.documents);
    let chunk_report = documents::chunk_report(&dedup.documents);
    let visual = documents::visual_report(&dedup.documents);
    let new_chunks = documents::new_chunk_ids(&dedup.documents);
    let reconciliation = reconcile_batch(
        &ctx,
        batch,
        batch_digest,
        &batch_id,
        persistence.as_ref(),
        &graph_fname,
        resolved.entry_revision,
    )
    .await?;
    let policy_subject = policy_subject(ctx.tenant_scope)?;
    let held_row_versions = read_held_row_versions(
        persistence.as_ref(),
        &graph_fname,
        &row_version_node_ids(ctx.tenant_scope, batch)?,
    )
    .await?;
    let paper_classes = paper_ingest::paper_classes(&ctx.schema_sources)?;
    let papers = PaperLookups {
        known: known_paper_nodes(
            batch,
            &resolved,
            persistence.as_ref(),
            &graph_fname,
            &paper_classes,
        )
        .await?,
        classes: paper_classes,
    };
    let mut admitted = admit_records(
        &ctx,
        batch,
        &authority,
        &resources.blob,
        &resolved,
        &policy_subject,
        RecordContext {
            documents: &dedup.documents,
            held_row_versions: &held_row_versions,
            receipt_id: &batch_id,
            receipt_digest: batch_digest.to_hex(),
            papers: &papers,
        },
    )?;
    // The bucket nodes of the originals and the links of the near duplicates commit with the
    // records (MEDULLA-INGEST-WORKER-R702.3, R702.4).
    for node_id in &dedup.node_ids {
        admitted.policies.push(policy(
            node_id,
            ctx.tenant_scope,
            &policy_subject,
            reconciliation.entry_revision,
        ));
    }
    // A refused, replayed or invalid-version record writes no node: a link from or to such a
    // record of this batch is dropped, and only the links written are counted.
    let written: BTreeSet<&str> = admitted
        .methods
        .iter()
        .filter_map(|method| match method {
            Method::AddNode { node_id, .. } => Some(node_id.as_str()),
            _ => None,
        })
        .collect();
    let batch_ids: BTreeSet<&str> = dedup
        .documents
        .iter()
        .map(|document| document.record_node_id.as_str())
        .collect();
    let usable = |id: &str| !batch_ids.contains(id) || written.contains(id);
    let mut dedup_methods = dedup.methods;
    dedup_methods.retain(|method| match method {
        Method::AddEdge {
            source_id,
            target_id,
            ..
        } => usable(source_id) && usable(target_id),
        _ => true,
    });
    let duplicates = dedup_methods
        .iter()
        .filter(|method| matches!(method, Method::AddEdge { .. }))
        .count() as u64;
    admitted.methods.extend(dedup_methods);
    admit_relationship_tombstones(
        &ctx,
        batch,
        &reconciliation.relationship_tombstones,
        &policy_subject,
        reconciliation.entry_revision,
        &mut admitted,
    )?;
    admit_relationships(
        RelationshipAdmissionContext {
            ctx: &ctx,
            batch,
            authority: &authority,
            blob: &resources.blob,
            resolved: &resolved,
            policy_subject: &policy_subject,
            persistence: persistence.as_ref(),
            graph_fname: &graph_fname,
        },
        &mut admitted,
    )?;
    admit_tombstones(
        &ctx,
        batch,
        &reconciliation.tombstones,
        &policy_subject,
        reconciliation.entry_revision,
        &mut admitted,
    )?;
    media_tag::materialize_media_tags(
        &ctx,
        batch,
        persistence.as_ref(),
        &graph_fname,
        &policy_subject,
        reconciliation.entry_revision,
        &mut admitted,
    )
    .await?;
    media_derivation::materialize_media_derivations(
        &ctx,
        batch,
        &policy_subject,
        reconciliation.entry_revision,
        &mut admitted,
    )?;
    // Outside quality scores: scored against the tenant's approved rules, with the failure
    // streaks and the incidents they open committing in this envelope
    // (MEDULLA-UNIFIED-DATA-PLANE-R762.8).
    let (quality_methods, quality_policy_ids) = quality::admit_outside_scores(
        ctx.core.as_ref(),
        ctx.verified.tenant(),
        ctx.verified.agent_id(),
        batch,
        &resolved,
        medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
    )?;
    admitted.methods.extend(quality_methods);
    for node_id in &quality_policy_ids {
        admitted.policies.push(policy(
            node_id,
            ctx.tenant_scope,
            &policy_subject,
            reconciliation.entry_revision,
        ));
    }
    if let Some(marker) = reconciliation.marker.clone() {
        admitted.methods.push(marker);
    }
    admitted.policies.push(policy(
        &reconciliation.marker_id,
        ctx.tenant_scope,
        &policy_subject,
        reconciliation.entry_revision,
    ));
    let embedding_set = admitted_embedding_set(batch, &admitted.raw_admissions);
    admitted.methods.push(receipt_method(
        batch,
        &batch_id,
        &resolved,
        &reconciliation,
        &RawAdmissions {
            records: &admitted.raw_admissions,
            relationships: &admitted.relationship_raw_admissions,
        },
        ReceiptReports {
            governance: admitted.governance,
            row_versions: admitted.row_versions,
            papers: &admitted.papers,
            documents: medulla_source_types_machine::source_document::DocumentReport {
                duplicates,
                atoms_emitted,
                atoms_refused,
                ..chunk_report
            },
            visual: visual.clone(),
        },
        &embedding_set,
    )?);
    admitted.policies.push(policy(
        &batch_id,
        ctx.tenant_scope,
        &policy_subject,
        reconciliation.entry_revision,
    ));
    let mutation = compile_mutation(&ctx, &batch_id, admitted.methods)?;
    let previous_stream_digest = stream_content_digest(
        persistence.as_ref(),
        &graph_fname,
        &mutation,
        &reconciliation.marker_id,
    )
    .await?;
    let envelope = build_envelope(
        batch,
        &batch_id,
        EnvelopeContents {
            batch_digest,
            mutation,
            blobs: admitted.blobs,
            policies: admitted.policies,
            lineage: admitted.lineage,
            mapping_revision: reconciliation.entry_revision,
            stream_object_id: reconciliation.marker_id.clone(),
            previous_stream_digest,
        },
    )?;
    // Records admitted: a refused, replayed or invalid-version record writes nothing.
    let record_count = admitted.raw_admissions.len();
    Ok(PreparedSourceIngestion {
        class_reports: admitted.class_reports.clone(),
        envelope,
        batch_digest,
        mode: batch.mode,
        mappings: resolved.receipts,
        raw_admissions: admitted.raw_admissions,
        relationship_raw_admissions: admitted.relationship_raw_admissions,
        tombstones: tombstone_receipts(&ctx, batch, &reconciliation.tombstones)?,
        relationship_tombstones: relationship_tombstone_receipts(
            &reconciliation.relationship_tombstones,
        ),
        accepted_checkpoint: batch.provider_checkpoint.clone(),
        live_set_digest: reconciliation.live_set_digest,
        relationship_live_set_digest: reconciliation.relationship_live_set_digest,
        affected_count: (record_count
            + batch.relationships.len()
            + admitted.tombstone_count
            + reconciliation.relationship_tombstones.len()) as u64,
        relationship_count: batch.relationships.len() as u64,
        tombstoned_count: admitted.tombstone_count as u64,
        relationship_tombstoned_count: reconciliation.relationship_tombstones.len() as u64,
        governance: admitted.governance,
        row_versions: admitted.row_versions,
        papers: admitted.papers.clone(),
        documents: medulla_source_types_machine::source_document::DocumentReport {
            duplicates,
            atoms_emitted,
            atoms_refused,
            ..chunk_report
        },
        visual,
        facts: Default::default(),
        entailment_focus: Vec::new(),
        new_chunks,
        access: None,
        reconcile: None,
        containers: None,
        transcript: None,
        committed_graph_version: ctx.graph_version.saturating_add(1),
        quarantine: None,
        drift,
        embedding_set,
    })
}
/// The permission path of `prepare` for `access` and `groups` batches
/// (MEDULLA-INGEST-WORKER-R902.3): the pure admission of
/// [`permissions::admit_access`] and [`permissions::admit_groups`] run against the
/// records and groups the engine holds, and the accepted methods commit in one change
/// envelope. The envelope advances the stream's permission object, never the record
/// stream's cursor, so a permission sync cannot reorder record ingestion.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn prepare_extension_batch(
    ctx: PrepareContext<'_>,
    request: &SourceIngestionRequest,
) -> Result<PreparedSourceIngestion, String> {
    use medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchExtension;
    let batch = request.as_batch();
    let batch_digest = request.batch_digest()?;
    let batch_id = format!("source-ingest:{}", batch_digest.to_hex());
    let persistence = load_persistence(&ctx).await?;
    let graph_fname = medulla_kernel::persist::sanitize(ctx.graph_name);
    if let Some(record) = persistence
        .read_change_envelope(&graph_fname, &batch_id)
        .await?
    {
        return prepared_replay(ctx, batch, batch_digest, record.envelope);
    }
    let policy_subject = policy_subject(ctx.tenant_scope)?;
    let connector = batch.connector.as_str();
    let stream = batch.provider_checkpoint.stream.as_str();
    let mut methods = Vec::new();
    let mut policies = Vec::new();
    let mut proposal_items = Vec::new();
    let mut action_records: Vec<String> = Vec::new();
    let mut atoms_derived = 0u64;
    let mut derived_blobs: BTreeMap<
        String,
        medulla_protocol_types_result_contract::change_envelope::BlobReference,
    > = BTreeMap::new();
    let mut access = None;
    let mut fact_report = medulla_ingestion_types::extracted_fact::FactReport::default();
    let mut entailment_focus: Vec<String> = Vec::new();
    #[allow(unused_mut)]
    let mut reconcile: Option<medulla_ingestion_types::source_governance::ReconcileReport> = None;
    let mut transcript_receipt: Option<
        medulla_source_types_machine::source_transcript::TranscriptReceipt,
    > = None;
    let mut container_report: Option<medulla_ingestion_types::source_governance::ContainerReport> =
        None;
    match batch.extension.as_ref() {
        Some(SourceBatchExtension::Access(items)) => {
            let snapshots = decode_permission_items::<
                medulla_ingestion_types::source_governance::AccessSnapshot,
            >(items.as_slice(), |snapshot| {
                snapshot.validate().map_err(|error| error.to_string())
            })?;
            let node_id_of =
                |snapshot: &medulla_ingestion_types::source_governance::AccessSnapshot| {
                    source_node_id(ctx.tenant_scope, connector, stream, &snapshot.record_ref)
                };
            let held =
                read_held_records(persistence.as_ref(), &graph_fname, &snapshots, &node_id_of)
                    .await?;
            let admission = permissions::admit_access(
                &snapshots,
                &held,
                node_id_of,
                permission_clock_ms(),
                medulla_server_api_knob_config::knob_config::knobs().ingest_acl_stale_after_s,
            )?;
            access = Some(medulla_ingestion_types::source_governance::AccessReport {
                updated: admission.updates.len() as u64,
                refused: admission.refused.len() as u64,
                stale: admission.stale,
            });
            for update in admission.updates {
                policies.push(policy(
                    &update.node_id,
                    ctx.tenant_scope,
                    &update.subject_set_digest,
                    0,
                ));
                methods.push(update.method);
            }
        }
        Some(SourceBatchExtension::Groups(items)) => {
            let groups = decode_permission_items::<
                medulla_ingestion_types::source_governance::SourceGroup,
            >(items.as_slice(), |group| {
                group.validate().map_err(|error| error.to_string())
            })?;
            let admission = permissions::admit_groups(&groups, |group| {
                source_scoped_id(
                    "source_group",
                    b"eg/source-group-identity/v1",
                    [ctx.tenant_scope, connector, &group.source, &group.group_id],
                )
            })?;
            for update in admission.updates {
                policies.push(policy(
                    &update.node_id,
                    ctx.tenant_scope,
                    &policy_subject,
                    0,
                ));
                methods.push(update.method);
            }
        }
        #[cfg(all(
            feature = "redb",
            feature = "blob",
            feature = "query",
            feature = "modality-serving"
        ))]
        Some(SourceBatchExtension::Enumeration(page)) => {
            // An enumeration page stages its identifiers on the run node; the last page of a
            // complete run plans the held records the source no longer lists (R903.3).
            let connector_name = batch.connector.as_str();
            let marker = persistence
                .read_node(&graph_fname, &source_marker_id(ctx.tenant_scope, batch)?)
                .await?
                .map(|bytes| {
                    rmp_serde::from_slice::<SourceLiveSetMarker>(&bytes)
                        .map_err(|error| format!("SOURCE_RECONCILIATION_MARKER_INVALID: {error}"))
                })
                .transpose()?;
            let held = marker.map(|marker| marker.live_ids).unwrap_or_default();
            let run_id = sweep::run_node_id(ctx.tenant_scope, connector_name, stream)?;
            let plan_id = sweep::plan_node_id(ctx.tenant_scope, connector_name, stream)?;
            let staged = persistence
                .read_node(&graph_fname, &run_id)
                .await?
                .map(|bytes| {
                    rmp_serde::from_slice::<sweep::StagedRun>(&bytes)
                        .map_err(|error| format!("SOURCE_ENUMERATION_RUN_INVALID: {error}"))
                })
                .transpose()?;
            let existing_plan = persistence
                .read_node(&graph_fname, &plan_id)
                .await?
                .map(|bytes| {
                    rmp_serde::from_slice::<sweep::StoredPlan>(&bytes)
                        .map_err(|error| format!("SOURCE_RECONCILE_PLAN_INVALID: {error}"))
                })
                .transpose()?;
            let admin_override = ctx.verified.allows_action("source:reconcile:override");
            let admission = sweep::admit_enumeration(sweep::EnumerationInput {
                tenant: ctx.tenant_scope,
                connector: connector_name,
                stream,
                page,
                held: &held,
                staged,
                existing_plan,
                now_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
                grace_s: medulla_server_api_knob_config::knob_config::knobs()
                    .ingest_reconcile_grace_s,
                admin_override,
            })?;
            let lifted = admin_override && admission.missing_count * 100 > held.len() as u64 * 20;
            reconcile = Some(
                medulla_ingestion_types::source_governance::ReconcileReport {
                    ids_digest: admission.ids_digest.clone(),
                    missing_count: admission.missing_count,
                    deleted_count: 0,
                    override_principal: if lifted {
                        ctx.verified.principal().to_string()
                    } else {
                        String::new()
                    },
                },
            );
            policies.push(policy(&run_id, ctx.tenant_scope, &policy_subject, 0));
            if admission.plan.is_some() {
                policies.push(policy(&plan_id, ctx.tenant_scope, &policy_subject, 0));
            }
            methods.extend(admission.methods);
        }
        Some(SourceBatchExtension::Proposals(items)) => {
            let knobs = medulla_server_api_knob_config::knob_config::knobs();
            let submissions = proposals::decode_proposals(items.as_slice())?;
            // A proposal names only a sample this graph holds; another tenant's sample is as
            // unknown as an absent one (MEDULLA-INGEST-WORKER-R002.15).
            for sample_id in submissions.iter().filter_map(|s| s.sample_id.as_deref()) {
                let held = ctx
                    .core
                    .get_node_properties(&medulla_ingestion_types::ontology_sample::sample_node_id(
                        sample_id,
                    ))
                    .and_then(|blob| medulla_types::msgpack::decode_property_value(&blob).ok())
                    .is_some_and(|node| {
                        node.get("tenant").and_then(serde_json::Value::as_str)
                            == Some(ctx.tenant_scope)
                    });
                if !held {
                    return Err(format!(
                        "{}: no sample {sample_id}",
                        medulla_types_contract::contract::ServerErrorCode::SampleUnknown.as_str()
                    ));
                }
            }
            let admission = proposals::admit_proposals(
                &submissions,
                &medulla_ingestion_types::ontology_proposal::ProposalThresholds {
                    min_coverage: knobs.ingest_proposal_min_coverage,
                    max_redundancy: knobs.ingest_proposal_max_redundancy,
                },
            )?;
            for node_id in &admission.node_ids {
                policies.push(policy(node_id, ctx.tenant_scope, &policy_subject, 0));
            }
            proposal_items = admission.items;
            methods.extend(admission.methods);
        }
        Some(SourceBatchExtension::SkillDocuments(items)) => {
            // Typed skill documents, never mapped records (MEDULLA-REPO-INGEST-R002.1.6): each
            // compiles once, and a refusal refuses the batch before any write.
            let documents = skill_document::decode_skill_documents(items.as_slice())?;
            let lookup = skill_document::CatalogCapabilityLookup {
                type_digest: ctx.schema_sources.composed_digest(),
            };
            let held = read_held_containers(
                persistence.as_ref(),
                &graph_fname,
                &skill_document::held_ids(ctx.tenant_scope, connector, &documents)?,
            )
            .await?;
            let admission = skill_document::admit_skill(
                ctx.tenant_scope,
                connector,
                &documents,
                &lookup,
                &held,
            )?;
            for node_id in &admission.node_ids {
                policies.push(policy(node_id, ctx.tenant_scope, &policy_subject, 0));
            }
            methods.extend(admission.methods);
        }
        Some(SourceBatchExtension::Facts(body)) => {
            // Prose facts ground against the graph's compiled ontology and commit as
            // candidate claims and fact atoms (MEDULLA-INGEST-WORKER-R701.3).
            let decoded = facts::decode_facts(body)?;
            let facts_scope = facts::chunk_facts_scope(ctx.verified);
            let cache =
                facts::grounding_cache(&ctx.schema_sources, ctx.subclass_closure.as_deref())?;
            // The chunk the facts were read from grounds each claim and lets a
            // re-extraction supersede (MEDULLA-UNIFIED-DATA-PLANE-R651.7.7).
            let chunk = match batch.source_chunk.as_deref() {
                Some(chunk_id) => Some(
                    read_held_chunk(persistence.as_ref(), &graph_fname, &facts_scope, chunk_id)
                        .await?,
                ),
                None => None,
            };
            let held = read_held_claims(
                persistence.as_ref(),
                &graph_fname,
                &facts::held_claim_ids(&facts_scope, &decoded, chunk.as_ref())?,
            )
            .await?;
            let held_pairs = read_held_pairs(
                persistence.as_ref(),
                &graph_fname,
                &facts::held_pair_ids(&facts_scope, &decoded)?,
            )
            .await?;
            let min_shared = medulla_server_api_knob_config::knob_config::knobs()
                .ingest_link_min_shared_mentions;
            let admission = if decoded.batch.admission
                == medulla_ingestion_types::extracted_fact::AdmissionMode::Ontology
            {
                // The ontology is read before any fact is looked at: a graph with none refuses
                // the whole batch (MEDULLA-INGEST-WORKER-R921.5).
                let staged = decoded.batch.staging.as_ref().and_then(|_| {
                    ctx.core
                        .get_node_properties(facts::STAGING_ONTOLOGY_NODE)
                        .and_then(|blob| medulla_types::msgpack::decode_property_value(&blob).ok())
                });
                if decoded.batch.staging.is_some() && staged.is_none() {
                    return Err(format!(
                        "{}: the staging graph holds no proposal",
                        medulla_types_contract::contract::ServerErrorCode::OntologyNotAdmitted
                            .as_str()
                    ));
                }
                let inputs = facts::ontology_inputs(&ctx.schema_sources, staged.as_ref())?;
                let provenance = decoded.batch.provenance.as_ref().ok_or_else(|| {
                    "EXTRACTION_PROVENANCE_MISSING: an Ontology batch carries provenance"
                        .to_string()
                })?;
                let knobs = medulla_server_api_knob_config::knob_config::knobs();
                let focus = |iris: &[String]| facts::focus_reader(&ctx.core, iris);
                // Identity resolves through the candidate-source port the server assembly binds;
                // its default step is the label resolver (MEDULLA-UNIFIED-DATA-PLANE-R030.6).
                let source =
                    medulla_h_ingest_source::source_ingestion::entity_resolve::candidate_source(
                        &ctx.core,
                    );
                let resolver = source.resolver(&facts_scope);
                let resolve = |class: &str, label: &str| resolver(class, label);
                let admit = facts::OntologyAdmit {
                    graph: ctx.graph_name,
                    context: medulla_h_ingest_source::source_ingestion::ontology_admission::OntologyContext {
                        tenant: &facts_scope,
                        ontology: &inputs.ontology,
                        vocabulary: &inputs.vocabulary,
                        policy: inputs.policy.as_ref(),
                        focus: &focus,
                        resolve: &resolve,
                        max_rounds: u32::try_from(knobs.ingest_admission_max_rounds)
                            .unwrap_or(u32::MAX),
                        reasoning_steps: knobs.ingest_admission_reasoning_steps,
                    },
                    provenance,
                    core: &ctx.core,
                };
                facts::admit_ontology_facts(
                    &facts_scope,
                    &decoded,
                    &admit,
                    &facts::GroundingInputs {
                        cache: &cache,
                        held: &held,
                        held_pairs: &held_pairs,
                        min_shared,
                        chunk: chunk.as_ref(),
                    },
                )?
            } else {
                facts::admit_facts(
                    &facts_scope,
                    &decoded,
                    &cache,
                    &held,
                    &held_pairs,
                    min_shared,
                    chunk.as_ref(),
                )?
            };
            for node_id in &admission.node_ids {
                policies.push(policy(node_id, ctx.tenant_scope, &policy_subject, 0));
            }
            entailment_focus = admission.entailment_focus;
            fact_report = admission.report;
            methods.extend(admission.methods);
        }
        Some(SourceBatchExtension::Containers(items)) => {
            let found = containers::decode_containers(items.as_slice())?;
            let held = read_held_containers(
                persistence.as_ref(),
                &graph_fname,
                &containers::held_ids(ctx.tenant_scope, &found)?,
            )
            .await?;
            // One clock reading per batch, passed down: the planner reads no clock (R904.5).
            let synced_at = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
            let admission =
                containers::admit_containers(ctx.tenant_scope, &found, &held, synced_at)?;
            container_report = Some(admission.report.clone());
            for node_id in &admission.node_ids {
                policies.push(policy(node_id, ctx.tenant_scope, &policy_subject, 0));
            }
            methods.extend(admission.methods);
        }
        Some(SourceBatchExtension::Transcripts(items)) => {
            // Typed items, never mapped records: the batch does not resolve mappings. Every
            // refusal happens before any write (MEDULLA-INGEST-WORKER-R003.15).
            let decoded = transcript::decode_transcript_items(items.as_slice())?;
            let held =
                read_held_concepts(persistence.as_ref(), &graph_fname, &decoded.concept_ids())
                    .await?;
            let validated = transcript::validate_transcript(
                ctx.tenant_scope,
                request,
                &decoded.thread,
                &decoded.messages,
                |concept| held.contains(concept),
            )?;
            let admission = transcript::transcript_methods(&decoded, &validated)?;
            transcript_receipt = Some(transcript::transcript_receipt(
                &decoded,
                &validated,
                &admission,
                batch_digest,
                batch.provider_checkpoint.digest()?,
            )?);
            for node_id in &admission.node_ids {
                policies.push(policy(node_id, ctx.tenant_scope, &policy_subject, 0));
            }
            methods.extend(admission.methods);
        }
        Some(SourceBatchExtension::ActionRecords(items)) => {
            // Append-only provenance: every check runs before any write, and a refusal
            // refuses the whole batch (MEDULLA-DECISION-ENGINE-R869.2).
            let decoded = action_record::decode_action_items(items.as_slice())?;
            let mut held = action_record::read_held_nodes(
                persistence.as_ref(),
                &graph_fname,
                &action_record::first_read_ids(ctx.tenant_scope, &decoded)?,
            )
            .await?;
            let requests = action_record::read_held_nodes(
                persistence.as_ref(),
                &graph_fname,
                &action_record::second_read_ids(&ctx.core, &decoded),
            )
            .await?;
            held.extend(requests);
            let reads = action_record::ActionReads {
                held,
                core: ctx.core.clone(),
            };
            let admission = action_record::admit_actions(ctx.tenant_scope, &decoded, &reads)?;
            for node_id in &admission.node_ids {
                policies.push(policy(node_id, ctx.tenant_scope, &policy_subject, 0));
            }
            action_records = admission.record_ids;
            methods.extend(admission.methods);
        }
        Some(SourceBatchExtension::DerivedFragments(derived)) => {
            // Every check runs before any write; a refusal writes nothing (R922.4).
            let held = read_held_document(persistence.as_ref(), &graph_fname, &derived.document_id)
                .await?;
            let knobs = medulla_server_api_knob_config::knob_config::knobs();
            let chunking = documents::chunking_from_knobs()
                .map_err(|refusal| format!("{}: {}", refusal.code, refusal.detail))?;
            let admission = documents::admit_derived_fragments(
                ctx.tenant_scope,
                derived,
                held.as_ref(),
                &chunking,
                knobs.ingest_atom_max_tokens as usize,
            )?;
            let resources = load_resources(&ctx).await?;
            let authority = CarrierAuthority::from_verified(ctx.verified)?;
            for (digest, bytes) in &admission.blobs {
                let stored = admit_raw(&ctx, &authority, &resources.blob, bytes)?;
                debug_assert_eq!(&stored, digest);
                let reference = raw_blob_reference(&stored, bytes.len(), "text/plain");
                derived_blobs.insert(reference.blob_id.clone(), reference);
            }
            for node_id in &admission.node_ids {
                policies.push(policy(node_id, ctx.tenant_scope, &policy_subject, 0));
            }
            atoms_derived = admission.atoms_derived;
            methods.extend(admission.methods);
        }
        _ => {
            return Err(format!(
                "{}: extension batch carries no matching extension",
                medulla_types_contract::contract::ServerErrorCode::SourceBatchKindMismatch.as_str()
            ));
        }
    }
    let applied = methods.len() as u64;
    let stream_object_id = source_scoped_id(
        "source-permissions",
        b"eg/source-permission-stream/v1",
        [ctx.tenant_scope, connector, stream, ""],
    )?;
    policies.push(policy(
        &stream_object_id,
        ctx.tenant_scope,
        &policy_subject,
        0,
    ));
    methods.push(permission_receipt_method(
        batch,
        &batch_id,
        applied,
        &proposal_items,
        &action_records,
        PermissionReports {
            access,
            reconcile: reconcile.as_ref(),
            containers: container_report.as_ref(),
            transcript: transcript_receipt.as_ref(),
            facts: &fact_report,
            atoms_derived,
        },
    )?);
    policies.push(policy(&batch_id, ctx.tenant_scope, &policy_subject, 0));
    let mutation = compile_mutation(&ctx, &batch_id, methods)?;
    let previous_stream_digest = stream_content_digest(
        persistence.as_ref(),
        &graph_fname,
        &mutation,
        &stream_object_id,
    )
    .await?;
    let mut envelope = build_envelope(
        batch,
        &batch_id,
        EnvelopeContents {
            batch_digest,
            mutation,
            blobs: derived_blobs,
            policies,
            lineage: Vec::new(),
            mapping_revision: 0,
            stream_object_id,
            previous_stream_digest,
        },
    )?;
    envelope.cursor = None;
    Ok(PreparedSourceIngestion {
        class_reports: BTreeMap::new(),
        envelope,
        batch_digest,
        mode: batch.mode,
        mappings: Vec::new(),
        raw_admissions: Vec::new(),
        relationship_raw_admissions: Vec::new(),
        tombstones: Vec::new(),
        relationship_tombstones: Vec::new(),
        accepted_checkpoint: batch.provider_checkpoint.clone(),
        live_set_digest: None,
        relationship_live_set_digest: None,
        affected_count: applied,
        relationship_count: 0,
        tombstoned_count: 0,
        relationship_tombstoned_count: 0,
        governance: Default::default(),
        row_versions: Default::default(),
        documents: medulla_source_types_machine::source_document::DocumentReport {
            atoms_derived,
            ..Default::default()
        },
        visual: Vec::new(),
        papers: Default::default(),
        facts: fact_report,
        entailment_focus,
        new_chunks: Vec::new(),
        access,
        reconcile,
        containers: container_report,
        transcript: transcript_receipt,
        drift: Vec::new(),
        quarantine: None,
        committed_graph_version: ctx.graph_version.saturating_add(1),
        embedding_set: Default::default(),
    })
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn decode_permission_items<T: serde::de::DeserializeOwned>(
    items: &[medulla_source_types_machine::source_ingestion::SourceJson],
    validate: impl Fn(&T) -> Result<(), String>,
) -> Result<Vec<T>, String> {
    items
        .iter()
        .map(|item| {
            let value = item.value()?;
            let decoded: T = serde_json::from_value(value)
                .map_err(|error| format!("SOURCE_PERMISSION_INVALID: {error}"))?;
            validate(&decoded).map_err(|error| format!("SOURCE_PERMISSION_INVALID: {error}"))?;
            Ok(decoded)
        })
        .collect()
}
/// The concept ids a `transcripts` batch names that the request graph holds: one node read per
/// distinct id, before any write (MEDULLA-INGEST-WORKER-R003.15).
#[cfg(all(feature = "redb", feature = "blob"))]
async fn read_held_concepts(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    ids: &BTreeSet<String>,
) -> Result<BTreeSet<String>, String> {
    let mut held = BTreeSet::new();
    for id in ids {
        if persistence.read_node(graph_fname, id).await?.is_some() {
            held.insert(id.clone());
        }
    }
    Ok(held)
}
/// The held properties of each container node a `containers` batch names; an absent node
/// has no entry.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn read_held_containers(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    ids: &BTreeSet<String>,
) -> Result<BTreeMap<String, serde_json::Value>, String> {
    let mut held = BTreeMap::new();
    for id in ids {
        let Some(bytes) = persistence.read_node(graph_fname, id).await? else {
            continue;
        };
        let properties: serde_json::Value = rmp_serde::from_slice(&bytes).map_err(|error| {
            format!(
                "{}: held container: {error}",
                medulla_types_contract::contract::ServerErrorCode::SourceContainerInvalid.as_str()
            )
        })?;
        held.insert(id.clone(), properties);
    }
    Ok(held)
}
/// The chunk a `facts` batch names and the claims an earlier extraction of it grounded.
/// A chunk the graph does not hold refuses the batch (MEDULLA-UNIFIED-DATA-PLANE-R651.7.7).
#[cfg(all(feature = "redb", feature = "blob"))]
async fn read_held_chunk(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    tenant: &str,
    chunk_id: &str,
) -> Result<facts::HeldChunk, String> {
    let decode = |bytes: Vec<u8>| -> Result<serde_json::Value, String> {
        rmp_serde::from_slice(&bytes)
            .map_err(|error| format!("SOURCE_BATCH_KIND_MISMATCH: held chunk: {error}"))
    };
    let Some(bytes) = persistence.read_node(graph_fname, chunk_id).await? else {
        return Err(format!(
            "SOURCE_BATCH_KIND_MISMATCH: source_chunk names no stored chunk: {chunk_id}"
        ));
    };
    let properties = decode(bytes)?;
    let prior = match persistence
        .read_node(graph_fname, &facts::chunk_facts_id(tenant, chunk_id)?)
        .await?
    {
        Some(bytes) => facts::held_chunk_claims(&decode(bytes)?),
        None => BTreeSet::new(),
    };
    facts::held_chunk(chunk_id, &properties, prior)
}
/// The candidate claims `ids` name that the graph already holds, with the unit hash and
/// confidence each stores (MEDULLA-INGEST-WORKER-R701.5). An absent claim has no entry.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn read_held_claims(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    ids: &BTreeSet<String>,
) -> Result<BTreeMap<String, facts::HeldClaim>, String> {
    let mut held = BTreeMap::new();
    for id in ids {
        let Some(bytes) = persistence.read_node(graph_fname, id).await? else {
            continue;
        };
        let properties: serde_json::Value = rmp_serde::from_slice(&bytes)
            .map_err(|error| format!("SOURCE_BATCH_KIND_MISMATCH: held claim: {error}"))?;
        if let Some(claim) = facts::held_claim(&properties) {
            held.insert(id.clone(), claim);
        }
    }
    Ok(held)
}
/// The atom ids each entity-pair node `ids` names holds, so shared mentions count across
/// batches (MEDULLA-INGEST-WORKER-R701.7). An absent pair has no entry.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn read_held_pairs(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    ids: &BTreeSet<String>,
) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let mut held = BTreeMap::new();
    for id in ids {
        let Some(bytes) = persistence.read_node(graph_fname, id).await? else {
            continue;
        };
        let properties: serde_json::Value = rmp_serde::from_slice(&bytes)
            .map_err(|error| format!("SOURCE_BATCH_KIND_MISMATCH: held pair: {error}"))?;
        if let Some(atoms) = facts::held_pair_atoms(&properties) {
            held.insert(id.clone(), atoms);
        }
    }
    Ok(held)
}
/// The durable near-duplicate buckets `bucket_ids` name and the signature of each original they
/// hold (MEDULLA-INGEST-WORKER-R702.3). An absent bucket or member has no entry; a member whose
/// signature is not `signature_len` long is skipped.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn read_lsh_candidates(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    bucket_ids: &BTreeSet<String>,
    signature_len: usize,
) -> Result<documents::LshCandidates, String> {
    let mut candidates = documents::LshCandidates::default();
    let mut member_ids = BTreeSet::new();
    for bucket_id in bucket_ids {
        let Some(bytes) = persistence.read_node(graph_fname, bucket_id).await? else {
            continue;
        };
        let properties: serde_json::Value = rmp_serde::from_slice(&bytes)
            .map_err(|error| format!("DOCUMENT_NORMALIZATION_FAILED: held bucket: {error}"))?;
        let members: Vec<String> = properties
            .get("members")
            .and_then(serde_json::Value::as_array)
            .map(|members| {
                members
                    .iter()
                    .filter_map(|member| member.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        member_ids.extend(members.iter().cloned());
        candidates.buckets.insert(bucket_id.clone(), members);
    }
    for member_id in member_ids {
        let Some(bytes) = persistence.read_node(graph_fname, &member_id).await? else {
            continue;
        };
        let properties: serde_json::Value = rmp_serde::from_slice(&bytes)
            .map_err(|error| format!("DOCUMENT_NORMALIZATION_FAILED: held member: {error}"))?;
        let signature: Option<Vec<u64>> = properties
            .get("minhash_signature")
            .and_then(serde_json::Value::as_array)
            .and_then(|values| values.iter().map(serde_json::Value::as_u64).collect());
        let first_version = properties
            .get("minhash_first_version")
            .and_then(serde_json::Value::as_u64);
        if let (Some(signature), Some(first_version)) = (signature, first_version) {
            if signature.len() == signature_len {
                candidates.members.insert(
                    member_id,
                    documents::StoredSignature {
                        signature,
                        first_version,
                    },
                );
            }
        }
    }
    Ok(candidates)
}
/// The node ids of the records of `batch` whose payload carries `_row_version`
/// (MEDULLA-INGEST-WORKER-R901.2).
#[cfg(all(feature = "redb", feature = "blob"))]
fn row_version_node_ids(
    tenant: &str,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
) -> Result<BTreeSet<String>, String> {
    let mut ids = BTreeSet::new();
    for record in &batch.records {
        let payload = record.payload.value()?;
        let carries = payload
            .as_object()
            .is_some_and(|fields| fields.contains_key(row_version::ROW_VERSION_MEMBER));
        if carries {
            ids.insert(source_node_id(
                tenant,
                batch.connector.as_str(),
                record.stream.as_str(),
                &record.record_id,
            )?);
        }
    }
    Ok(ids)
}
/// The row version each of `node_ids` already holds: one node read per record that carries
/// `_row_version`. A node that is absent or holds no row version has no entry
/// (MEDULLA-INGEST-WORKER-R901.2).
#[cfg(all(feature = "redb", feature = "blob"))]
async fn read_held_row_versions(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    node_ids: &BTreeSet<String>,
) -> Result<BTreeMap<String, row_version::HeldRowVersion>, String> {
    let mut held = BTreeMap::new();
    for node_id in node_ids {
        let Some(bytes) = persistence.read_node(graph_fname, node_id).await? else {
            continue;
        };
        let properties: serde_json::Value = rmp_serde::from_slice(&bytes)
            .map_err(|error| format!("ROW_VERSION_INVALID: held record: {error}"))?;
        if let Some(version) = row_version::HeldRowVersion::of_properties(&properties) {
            held.insert(node_id.clone(), version);
        }
    }
    Ok(held)
}
/// What the engine holds about each record an access batch names.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn read_held_records(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    snapshots: &[medulla_ingestion_types::source_governance::AccessSnapshot],
    node_id_of: &impl Fn(
        &medulla_ingestion_types::source_governance::AccessSnapshot,
    ) -> Result<String, String>,
) -> Result<BTreeMap<String, permissions::HeldRecord>, String> {
    let mut held = BTreeMap::new();
    for snapshot in snapshots {
        let node_id = node_id_of(snapshot)?;
        let Some(bytes) = persistence.read_node(graph_fname, &node_id).await? else {
            continue;
        };
        let properties: serde_json::Map<String, serde_json::Value> = rmp_serde::from_slice(&bytes)
            .map_err(|error| format!("SOURCE_PERMISSION_INVALID: held record: {error}"))?;
        held.insert(
            snapshot.record_ref.clone(),
            permissions::HeldRecord {
                acl_version: properties
                    .get(permissions::ACL_VERSION_PROPERTY)
                    .and_then(serde_json::Value::as_u64),
                acl_synced_at_ms: properties
                    .get(permissions::ACL_SYNCED_PROPERTY)
                    .and_then(serde_json::Value::as_u64),
                markings: properties
                    .get("source_access_markings")
                    .and_then(serde_json::Value::as_array)
                    .map(|markings| {
                        markings
                            .iter()
                            .filter_map(|marking| marking.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default(),
            },
        );
    }
    Ok(held)
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn permission_clock_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}
/// The stored document node `document_id` names, or `None` when it is absent or is not a
/// document (MEDULLA-INGEST-WORKER-R922.3).
#[cfg(all(feature = "redb", feature = "blob"))]
async fn read_held_document(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    document_id: &str,
) -> Result<Option<documents::HeldDocument>, String> {
    let Some(bytes) = persistence.read_node(graph_fname, document_id).await? else {
        return Ok(None);
    };
    let properties: serde_json::Map<String, serde_json::Value> = rmp_serde::from_slice(&bytes)
        .map_err(|error| format!("INTERNAL: stored document {document_id}: {error}"))?;
    Ok(Some(documents::HeldDocument { properties }))
}
/// The reports a permission batch receipt carries.
#[cfg(all(feature = "redb", feature = "blob"))]
struct PermissionReports<'a> {
    access: Option<medulla_ingestion_types::source_governance::AccessReport>,
    reconcile: Option<&'a medulla_ingestion_types::source_governance::ReconcileReport>,
    containers: Option<&'a medulla_ingestion_types::source_governance::ContainerReport>,
    transcript: Option<&'a medulla_source_types_machine::source_transcript::TranscriptReceipt>,
    facts: &'a medulla_ingestion_types::extracted_fact::FactReport,
    /// Atoms of derived text a `derived_fragments` batch wrote (MEDULLA-INGEST-WORKER-R922.5).
    atoms_derived: u64,
}
/// The receipt node of a permission batch; it carries the replay fields of a record
/// receipt with empty record sections.
#[cfg(all(feature = "redb", feature = "blob"))]
fn permission_receipt_method(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    batch_id: &str,
    applied: u64,
    proposal_items: &[proposals::ProposalItemReceipt],
    action_records: &[String],
    reports: PermissionReports<'_>,
) -> Result<Method, String> {
    let PermissionReports {
        access,
        reconcile,
        containers,
        transcript,
        facts,
        atoms_derived,
    } = reports;
    let mut properties = serde_json::json!({
        "type": "SourceIngestionReceipt",
        "connector": batch.connector.as_str(),
        "mode": batch.mode,
        "kind": batch.kind,
        "mappings": [],
        "raw_admissions": [],
        "relationship_raw_admissions": [],
        "checkpoint": batch.provider_checkpoint,
        "checkpoint_digest": batch.provider_checkpoint.digest()?.to_hex(),
        "content_hash": batch.provider_checkpoint.content_hash,
        "live_set_digest": null,
        "relationship_live_set_digest": null,
        "withdrawals": [],
        "relationship_tombstones": [],
        "governance": medulla_ingestion_types::source_governance::GovernanceReport::default(),
        "record_count": 0,
        "relationship_count": 0,
        "tombstoned_count": 0,
        "relationship_tombstoned_count": 0,
        "affected_count": applied,
    });
    if let Some(reconcile) = reconcile {
        properties["reconcile"] = serde_json::to_value(reconcile)
            .map_err(|error| format!("reconcile receipt encoding failed: {error}"))?;
    }
    if let Some(containers) = containers {
        properties["containers"] = serde_json::to_value(containers)
            .map_err(|error| format!("containers receipt encoding failed: {error}"))?;
    }
    if let Some(transcript) = transcript {
        properties["transcript"] = serde_json::to_value(transcript)
            .map_err(|error| format!("transcript receipt encoding failed: {error}"))?;
    }
    if *facts != Default::default() {
        // The per-unit outcomes of a `facts` batch (MEDULLA-INGEST-WORKER-R701.5).
        properties["facts"] = serde_json::to_value(facts)
            .map_err(|error| format!("facts receipt encoding failed: {error}"))?;
    }
    if atoms_derived > 0 {
        properties["documents"] = serde_json::to_value(
            medulla_source_types_machine::source_document::DocumentReport {
                atoms_derived,
                ..Default::default()
            },
        )
        .map_err(|error| format!("documents receipt encoding failed: {error}"))?;
    }
    if let Some(access) = access {
        properties["access"] = serde_json::to_value(access)
            .map_err(|error| format!("access receipt encoding failed: {error}"))?;
    }
    if !proposal_items.is_empty() {
        // The per-item judgments of a `proposals` batch (MEDULLA-INGEST-WORKER-R002.3).
        properties["proposals"] = serde_json::to_value(proposal_items)
            .map_err(|error| format!("proposal receipt encoding failed: {error}"))?;
    }
    if !action_records.is_empty() {
        // The record node of each item of an `action_records` batch, a repeat naming the
        // held node (MEDULLA-DECISION-ENGINE-R869.2).
        properties["action_records"] = serde_json::json!(action_records);
    }
    Ok(Method::AddNode {
        node_id: batch_id.into(),
        properties_msgpack: rmp_serde::to_vec_named(&properties)
            .map_err(|error| format!("permission receipt encoding failed: {error}"))?,
    })
}
/// The embedding set of the records this batch admitted (R079.6): a record
/// governance refused contributes no column value.
#[cfg(all(feature = "redb", feature = "blob"))]
fn admitted_embedding_set(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    raw_admissions: &[RawAdmissionReceipt],
) -> medulla_h_ingest_repository::ingestion_admission::EmbeddingSet {
    let admitted: BTreeSet<(&str, &str)> = raw_admissions
        .iter()
        .map(|raw| (raw.stream.as_str(), raw.record_id.as_str()))
        .collect();
    let knobs =
        medulla_decision_policy_types::decision::ingestion_admission::AdmissionKnobs::from_policy(
            &medulla_decision_statistical_types::decision::policy::DecisionPolicy::engine_default(),
        );
    medulla_h_ingest_repository::ingestion_admission::build_embedding_set(
        batch.records.iter().filter(|record| {
            admitted.contains(&(record.stream.as_str(), record.record_id.as_str()))
        }),
        &knobs,
    )
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn authorize_ingestion(ctx: &PrepareContext<'_>) -> Result<(), String> {
    if ctx.verified.allows_method("source:ingest", true) {
        Ok(())
    } else {
        Err("ACCESS_DENIED: source ingestion requires source:ingest".into())
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn authorize_empty_reconciliation(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
) -> Result<(), String> {
    let empty_live_set = batch
        .authoritative_live_ids
        .as_ref()
        .is_some_and(|ids| ids.is_empty())
        || is_authoritative_empty_full(batch);
    let allowed = ctx
        .verified
        .claims()
        .scopes
        .iter()
        .any(|scope| scope == "source:reconcile-empty");
    if empty_live_set && !allowed {
        Err("ACCESS_DENIED: empty reconciliation requires source:reconcile-empty".into())
    } else {
        Ok(())
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
struct IngestionResources {
    agent_library: Arc<medulla_persistence_records::agent_library::AgentLibraryStore>,
    blob: Arc<medulla_server_blob::blob::BlobCursors>,
}
#[cfg(all(feature = "redb", feature = "blob"))]
struct AdmittedRecords {
    raw_admissions: Vec<RawAdmissionReceipt>,
    relationship_raw_admissions: Vec<RawRelationshipAdmissionReceipt>,
    blobs: BTreeMap<String, medulla_protocol_types_result_contract::change_envelope::BlobReference>,
    /// The raw blob each record node of the batch carries, keyed by node id: the real content
    /// digest the blob ledger holds (MEDULLA-MEDIA-VOCAB-R650.3).
    record_blobs:
        BTreeMap<String, medulla_protocol_types_result_contract::change_envelope::BlobReference>,
    methods: Vec<Method>,
    lineage: Vec<medulla_protocol_types_result_contract::change_envelope::LineageRecord>,
    policies: Vec<medulla_protocol_types_result_contract::change_envelope::PolicyRecord>,
    tombstone_count: usize,
    governance: medulla_ingestion_types::source_governance::GovernanceReport,
    row_versions: medulla_ingestion_types::source_governance::RowVersionReport,
    /// The papers refused by their identity, receipt or provenance checks (R002.5.5).
    papers: medulla_types_contract::paper_ingest::PaperReport,
    /// What the batch did to each ontology class, keyed by class name (R606.5).
    class_reports: BTreeMap<String, medulla_types::ingest_materialize::IngestBatchReport>,
}
#[cfg(all(feature = "redb", feature = "blob"))]
struct ResolvedIngestionMappings {
    entities: BTreeMap<
        String,
        medulla_persistence_catalog_ledgers::connector_pack::ResolvedConnectorSchemaMapping,
    >,
    relationships: BTreeMap<
        String,
        medulla_persistence_catalog_ledgers::connector_pack::ResolvedConnectorRelationshipMapping,
    >,
    receipts: Vec<SourceMappingReceipt>,
    entry_revision: Option<u64>,
}
#[cfg(all(feature = "redb", feature = "blob"))]
struct ReconciliationPlan {
    tombstones: Vec<SourceWithdrawal>,
    relationship_tombstones: Vec<PlannedRelationshipTombstone>,
    live_set_digest: Option<Digest256>,
    relationship_live_set_digest: Option<Digest256>,
    marker: Option<Method>,
    marker_id: String,
    entry_revision: u64,
}
#[cfg(all(feature = "redb", feature = "blob"))]
async fn load_persistence(
    ctx: &PrepareContext<'_>,
) -> Result<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>, String> {
    let state = ctx.state.read().await;
    state.persistence.clone().ok_or_else(|| {
        "SOURCE_INGESTION_UNAVAILABLE: graph persistence is not configured".to_string()
    })
}
#[cfg(all(feature = "redb", feature = "blob"))]
async fn load_resources(ctx: &PrepareContext<'_>) -> Result<IngestionResources, String> {
    let state = ctx.state.read().await;
    Ok(IngestionResources {
        agent_library: state.agent_library().ok_or_else(|| {
            "SOURCE_INGESTION_UNAVAILABLE: Agent Library is not configured".to_string()
        })?,
        blob: state
            .blob_cursors()
            .cloned()
            .ok_or_else(|| "SOURCE_INGESTION_UNAVAILABLE: raw CAS is not configured".to_string())?,
    })
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn resolve_mappings(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    resources: &IngestionResources,
) -> Result<ResolvedIngestionMappings, String> {
    // The request has no tenant or mapping body. Both are resolved exclusively
    // through verified server authority, and every resolver error is terminal.
    // Packs are keyed by the verified tenant, the same key import writes.
    let pack_tenant =
        medulla_persistence_catalog_ledgers::connector_pack::pack_tenant_key(ctx.verified);
    let mut entities = BTreeMap::new();
    let mut relationships = BTreeMap::new();
    let mut receipts = Vec::new();
    let mut entry_revision = None;
    for record in &batch.records {
        if entities.contains_key(&record.mapping_reference) {
            continue;
        }
        let resolved = resources.agent_library.resolve_connector_schema_mapping(
            pack_tenant,
            &batch.connector,
            &record.mapping_reference,
        )?;
        bind_mapping_revision(&mut entry_revision, resolved.entry_revision)?;
        receipts.push(SourceMappingReceipt {
            kind: SourceMappingKind::Entity,
            mapping_reference: resolved.mapping_reference.clone(),
            mapping_digest: mapping_digest(&resolved.schema_mapping)?,
            connector_pack_content_digest: resolved.content_digest,
            catalog: resolved.catalog.clone(),
        });
        entities.insert(record.mapping_reference.clone(), resolved);
    }
    for relationship in &batch.relationships {
        if relationships.contains_key(&relationship.relation_reference) {
            continue;
        }
        let resolved = resources
            .agent_library
            .resolve_connector_relationship_mapping(
                pack_tenant,
                &batch.connector,
                &relationship.relation_reference,
            )?;
        bind_mapping_revision(&mut entry_revision, resolved.entry_revision)?;
        receipts.push(SourceMappingReceipt {
            kind: SourceMappingKind::Relationship,
            mapping_reference: resolved.relation_reference.clone(),
            mapping_digest: relationship_mapping_digest(&resolved.relation)?,
            connector_pack_content_digest: resolved.content_digest,
            catalog: resolved.catalog.clone(),
        });
        relationships.insert(relationship.relation_reference.clone(), resolved);
    }
    receipts.sort_by(|left, right| left.mapping_reference.cmp(&right.mapping_reference));
    if entry_revision.is_none() {
        entry_revision = Some(
            resources
                .agent_library
                .resolve_connector_ingestion_revision(pack_tenant, &batch.connector)?,
        );
    }
    Ok(ResolvedIngestionMappings {
        entities,
        relationships,
        receipts,
        entry_revision,
    })
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn bind_mapping_revision(current: &mut Option<u64>, revision: u64) -> Result<(), String> {
    if current.is_some_and(|current| current != revision) {
        return Err("STALE_MAPPING_REFERENCE: mappings resolve to different pack revisions".into());
    }
    *current = Some(revision);
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceLiveSetMarker {
    #[serde(rename = "type")]
    node_type: String,
    connector: String,
    stream: String,
    live_ids: Vec<SourceEntityRef>,
    live_relationships: Vec<SourceLiveRelationship>,
    live_set_digest: Option<Digest256>,
    relationship_live_set_digest: Option<Digest256>,
    checkpoint: medulla_source_types_machine::source_ingestion::SourceCheckpoint,
    checkpoint_digest: Digest256,
    batch_digest: Digest256,
    receipt_id: String,
    committed_graph_version: u64,
    mapping_revision: u64,
}
#[cfg(all(feature = "redb", feature = "blob"))]
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceLiveRelationship {
    relationship_id: String,
    source: SourceEntityRef,
    target: SourceEntityRef,
}
#[cfg(all(feature = "redb", feature = "blob"))]
struct PlannedRelationshipTombstone {
    relationship: SourceLiveRelationship,
    reason: String,
}
#[cfg(all(feature = "redb", feature = "blob"))]
struct EntityReconciliation {
    live_ids: Vec<SourceEntityRef>,
    live_set_digest: Option<Digest256>,
    tombstones: Vec<SourceWithdrawal>,
}
#[cfg(all(feature = "redb", feature = "blob"))]
struct RelationshipReconciliation {
    live_relationships: Vec<SourceLiveRelationship>,
    live_set_digest: Option<Digest256>,
    tombstones: Vec<PlannedRelationshipTombstone>,
}
#[cfg(all(feature = "redb", feature = "blob"))]
#[derive(serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct SourceRelationshipMarker {
    #[serde(rename = "type")]
    node_type: String,
    relationship_id: String,
    source_id: String,
    target_id: String,
    relation_reference: String,
    raw_digest: Digest256,
}
#[cfg(all(feature = "redb", feature = "blob"))]
async fn reconcile_batch(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    batch_digest: Digest256,
    receipt_id: &str,
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    resolved_revision: Option<u64>,
) -> Result<ReconciliationPlan, String> {
    let marker_id = source_marker_id(ctx.tenant_scope, batch)?;
    let prior = persistence
        .read_node(graph_fname, &marker_id)
        .await?
        .map(|bytes| {
            rmp_serde::from_slice::<SourceLiveSetMarker>(&bytes)
                .map_err(|error| format!("SOURCE_RECONCILIATION_MARKER_INVALID: {error}"))
        })
        .transpose()?;
    let prior_live: BTreeSet<_> = prior
        .as_ref()
        .map(|marker| marker.live_ids.iter().cloned().collect())
        .unwrap_or_default();
    let entities = reconcile_entities(batch, &prior_live, prior.as_ref())?;
    if let Some(unknown) = entities
        .tombstones
        .iter()
        .find(|withdrawal| !prior_live.contains(&withdrawal.entity))
    {
        return Err(format!(
            "SOURCE_WITHDRAWAL_UNKNOWN: {} is not in the durable live set",
            unknown.entity.record_id
        ));
    }
    if batch.mode == SourceIngestionMode::Reconcile {
        validate_authoritative_live_targets(ctx, batch, persistence, graph_fname)?;
    }
    validate_tombstone_targets(ctx, batch, &entities.tombstones, persistence, graph_fname)?;
    let relationships = reconcile_relationships(
        ctx.tenant_scope,
        batch,
        prior.as_ref(),
        &entities.tombstones,
    )?;
    let entry_revision = resolved_revision
        .or_else(|| prior.as_ref().map(|marker| marker.mapping_revision))
        .ok_or_else(|| {
            "SOURCE_MAPPING_AUTHORITY_UNAVAILABLE: submission has no resolved mapping and no prior authority marker"
                .to_string()
        })?;
    let marker = SourceLiveSetMarker {
        node_type: "SourceLiveSetMarker".into(),
        connector: batch.connector.as_str().into(),
        stream: batch.provider_checkpoint.stream.as_str().into(),
        live_ids: entities.live_ids,
        live_relationships: relationships.live_relationships,
        live_set_digest: entities.live_set_digest,
        relationship_live_set_digest: relationships.live_set_digest,
        checkpoint: batch.provider_checkpoint.clone(),
        checkpoint_digest: batch.provider_checkpoint.digest()?,
        batch_digest,
        receipt_id: receipt_id.into(),
        committed_graph_version: ctx.graph_version.saturating_add(1),
        mapping_revision: entry_revision,
    };
    Ok(ReconciliationPlan {
        tombstones: entities.tombstones,
        relationship_tombstones: relationships.tombstones,
        live_set_digest: entities.live_set_digest,
        relationship_live_set_digest: relationships.live_set_digest,
        marker: Some(Method::AddNode {
            node_id: marker_id.clone(),
            properties_msgpack: rmp_serde::to_vec_named(&marker)
                .map_err(|error| format!("source live-set marker encoding failed: {error}"))?,
        }),
        marker_id,
        entry_revision,
    })
}
/// The stream's durable content-version digest, which the next batch must
/// chain from. The content version is keyed by the stream's live-set marker
/// identity (one object per tenant, connector and stream), not by the
/// per-batch receipt id, so a second batch to the same stream finds the prior
/// version the commit precondition checks. A stream with no stored version
/// (its first batch, or batches committed before this keying) chains from none.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn stream_content_digest(
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    mutation: &medulla_protocol_types::mutation_batch::MutationBatch,
    stream_object_id: &str,
) -> Result<Option<String>, String> {
    Ok(persistence
        .read_content_version(
            graph_fname,
            mutation.identity.tenant().as_str(),
            stream_object_id,
        )
        .await?
        .map(|version| version.digest))
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn reconcile_entities(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    prior_live: &BTreeSet<SourceEntityRef>,
    prior: Option<&SourceLiveSetMarker>,
) -> Result<EntityReconciliation, String> {
    if batch.mode == SourceIngestionMode::Reconcile {
        return reconcile_authoritative_entities(batch, prior_live);
    }
    if is_authoritative_empty_full(batch) {
        return Ok(EntityReconciliation {
            live_ids: Vec::new(),
            live_set_digest: Some(digest_live_set(&[])?),
            tombstones: prior_live
                .iter()
                .cloned()
                .map(|entity| SourceWithdrawal {
                    entity,
                    reason: "absent_from_authoritative_empty_full_snapshot".into(),
                })
                .collect(),
        });
    }
    let mut observed = prior_live.clone();
    observed.extend(batch.records.iter().map(|record| SourceEntityRef {
        stream: record.stream.clone(),
        record_id: record.record_id.clone(),
    }));
    let withdrawn: BTreeSet<_> = batch
        .withdrawals
        .iter()
        .map(|withdrawal| withdrawal.entity.clone())
        .collect();
    let live_ids: Vec<_> = observed.difference(&withdrawn).cloned().collect();
    let changed = !batch.withdrawals.is_empty() || !batch.records.is_empty();
    Ok(EntityReconciliation {
        live_set_digest: if changed {
            Some(digest_live_set(&live_ids)?)
        } else {
            prior.and_then(|marker| marker.live_set_digest)
        },
        live_ids,
        tombstones: batch.withdrawals.as_slice().to_vec(),
    })
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn reconcile_authoritative_entities(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    prior_live: &BTreeSet<SourceEntityRef>,
) -> Result<EntityReconciliation, String> {
    let current: BTreeSet<_> = batch
        .authoritative_live_ids
        .as_ref()
        .ok_or_else(|| "reconcile ingestion requires authoritative_live_ids".to_string())?
        .iter()
        .cloned()
        .collect();
    let live_ids: Vec<_> = current.iter().cloned().collect();
    Ok(EntityReconciliation {
        live_set_digest: Some(digest_live_set(&live_ids)?),
        live_ids,
        tombstones: prior_live
            .difference(&current)
            .cloned()
            .map(|entity| SourceWithdrawal {
                entity,
                reason: "absent_from_authoritative_snapshot".into(),
            })
            .collect(),
    })
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn reconcile_relationships(
    tenant: &str,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    prior: Option<&SourceLiveSetMarker>,
    entity_tombstones: &[SourceWithdrawal],
) -> Result<RelationshipReconciliation, String> {
    let prior_relationships = relationship_state_by_id(
        prior
            .map(|marker| marker.live_relationships.as_slice())
            .unwrap_or_default(),
    );
    let current_relationships = submitted_relationship_state(tenant, batch)?;
    let authoritative =
        batch.mode == SourceIngestionMode::Reconcile || is_authoritative_empty_full(batch);
    let mut retained =
        retained_relationship_state(&prior_relationships, &current_relationships, authoritative)?;
    let tombstoned_entities: BTreeSet<_> = entity_tombstones
        .iter()
        .map(|item| item.entity.clone())
        .collect();
    retained.retain(|_, relationship| {
        !tombstoned_entities.contains(&relationship.source)
            && !tombstoned_entities.contains(&relationship.target)
    });
    let tombstones =
        planned_relationship_tombstones(&prior_relationships, &retained, &tombstoned_entities);
    let live_relationships: Vec<_> = retained.into_values().collect();
    let changed = authoritative || !current_relationships.is_empty() || !tombstones.is_empty();
    Ok(RelationshipReconciliation {
        live_set_digest: if changed {
            Some(digest_relationship_live_set(&live_relationships)?)
        } else {
            prior.and_then(|marker| marker.relationship_live_set_digest)
        },
        live_relationships,
        tombstones,
    })
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn relationship_state_by_id(
    relationships: &[SourceLiveRelationship],
) -> BTreeMap<String, SourceLiveRelationship> {
    relationships
        .iter()
        .cloned()
        .map(|relationship| (relationship.relationship_id.clone(), relationship))
        .collect()
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn submitted_relationship_state(
    tenant: &str,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
) -> Result<BTreeMap<String, SourceLiveRelationship>, String> {
    batch
        .relationships
        .iter()
        .map(|relationship| {
            let relationship_id = canonical_relationship_id(tenant, batch, relationship)?;
            let state = SourceLiveRelationship {
                relationship_id,
                source: relationship.source.clone(),
                target: relationship.target.clone(),
            };
            Ok((state.relationship_id.clone(), state))
        })
        .collect()
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn retained_relationship_state(
    prior: &BTreeMap<String, SourceLiveRelationship>,
    current: &BTreeMap<String, SourceLiveRelationship>,
    authoritative: bool,
) -> Result<BTreeMap<String, SourceLiveRelationship>, String> {
    if authoritative {
        return Ok(current.clone());
    }
    let mut retained = prior.clone();
    for (identity, relationship) in current {
        if retained
            .insert(identity.clone(), relationship.clone())
            .is_some_and(|prior| prior != *relationship)
        {
            return Err(
                "SOURCE_RELATIONSHIP_IDENTITY_CONFLICT: relationship endpoints changed".into(),
            );
        }
    }
    Ok(retained)
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn planned_relationship_tombstones(
    prior: &BTreeMap<String, SourceLiveRelationship>,
    retained: &BTreeMap<String, SourceLiveRelationship>,
    tombstoned_entities: &BTreeSet<SourceEntityRef>,
) -> Vec<PlannedRelationshipTombstone> {
    prior
        .iter()
        .filter(|(identity, _)| !retained.contains_key(*identity))
        .map(|(_, relationship)| PlannedRelationshipTombstone {
            relationship: relationship.clone(),
            reason: if tombstoned_entities.contains(&relationship.source)
                || tombstoned_entities.contains(&relationship.target)
            {
                "endpoint_withdrawn".into()
            } else {
                "absent_from_authoritative_snapshot".into()
            },
        })
        .collect()
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn is_authoritative_empty_full(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
) -> bool {
    batch.mode == SourceIngestionMode::Full
        && batch.records.is_empty()
        && batch.relationships.is_empty()
        && batch.empty_authoritative_approval.is_some()
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_tombstone_targets(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    withdrawals: &[SourceWithdrawal],
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
) -> Result<(), String> {
    for withdrawal in withdrawals {
        let node_id = source_node_id(
            ctx.tenant_scope,
            batch.connector.as_str(),
            withdrawal.entity.stream.as_str(),
            &withdrawal.entity.record_id,
        )?;
        if persistence
            .read_node_blocking(graph_fname, &node_id)?
            .is_none()
        {
            return Err(format!(
                "SOURCE_WITHDRAWAL_UNKNOWN: {} is not a live canonical entity",
                withdrawal.entity.record_id
            ));
        }
    }
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_authoritative_live_targets(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
) -> Result<(), String> {
    let observed: BTreeSet<_> = batch
        .records
        .iter()
        .map(|record| SourceEntityRef {
            stream: record.stream.clone(),
            record_id: record.record_id.clone(),
        })
        .collect();
    let live = batch
        .authoritative_live_ids
        .as_ref()
        .ok_or_else(|| "reconcile ingestion requires authoritative_live_ids".to_string())?;
    for entity in live.iter().filter(|entity| !observed.contains(*entity)) {
        let node_id = source_node_id(
            ctx.tenant_scope,
            batch.connector.as_str(),
            entity.stream.as_str(),
            &entity.record_id,
        )?;
        let properties = persistence
            .read_node_blocking(graph_fname, &node_id)?
            .ok_or_else(|| {
                format!(
                    "SOURCE_AUTHORITATIVE_LIVE_ID_UNKNOWN: {} has no canonical observation",
                    entity.record_id
                )
            })?;
        let properties: serde_json::Value = rmp_serde::from_slice(&properties)
            .map_err(|error| format!("SOURCE_AUTHORITATIVE_LIVE_ID_INVALID: {error}"))?;
        if properties
            .get("source_tombstoned")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            return Err(format!(
                "SOURCE_AUTHORITATIVE_LIVE_ID_WITHDRAWN: {} requires a new observation",
                entity.record_id
            ));
        }
    }
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn digest_live_set(live_ids: &[SourceEntityRef]) -> Result<Digest256, String> {
    let bytes = rmp_serde::to_vec_named(live_ids)
        .map_err(|error| format!("source live set encoding failed: {error}"))?;
    Digest256::framed(b"eg/source-live-set/v1", &[&bytes])
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn digest_relationship_live_set(
    relationships: &[SourceLiveRelationship],
) -> Result<Digest256, String> {
    let bytes = rmp_serde::to_vec_named(relationships)
        .map_err(|error| format!("source relationship live set encoding failed: {error}"))?;
    Digest256::framed(b"eg/source-relationship-live-set/v1", &[&bytes])
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn source_marker_id(
    tenant: &str,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
) -> Result<String, String> {
    source_marker_id_for(tenant, &batch.connector, &batch.provider_checkpoint.stream)
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn source_marker_id_for(
    tenant: &str,
    connector: &medulla_types_contract::contract::ResourceId,
    stream: &medulla_types_contract::contract::ResourceId,
) -> Result<String, String> {
    Ok(format!(
        "source-live-set:{}",
        Digest256::framed(
            b"eg/source-live-set-identity/v1",
            &[
                tenant.as_bytes(),
                connector.as_str().as_bytes(),
                stream.as_str().as_bytes(),
            ],
        )?
        .to_hex()
    ))
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn policy_subject(tenant: &str) -> Result<String, String> {
    Digest256::framed(
        b"eg/source-ingestion-policy-subject/v1",
        &[tenant.as_bytes()],
    )
    .map(|digest| digest.to_hex())
}
/// What `prepare` read or decided before any record is admitted.
#[cfg(all(feature = "redb", feature = "blob"))]
struct RecordContext<'a> {
    /// The normalized documents with their near-duplicate outcomes (R702.3).
    documents: &'a [documents::DocumentOutput],
    /// The row versions the record nodes already hold (R901.2).
    held_row_versions: &'a BTreeMap<String, row_version::HeldRowVersion>,
    /// The envelope id of the commit this batch writes (`source-ingest:<batch digest>`).
    receipt_id: &'a str,
    /// The batch digest, the content digest of that envelope.
    receipt_digest: String,
    /// The paper classes and the paper nodes the batch and the graph hold (R002.5).
    papers: &'a PaperLookups,
}
/// What the paper checks read before any record is admitted (MEDULLA-MEDIA-VOCAB-R002.5).
#[cfg(all(feature = "redb", feature = "blob"))]
struct PaperLookups {
    classes: Arc<BTreeSet<String>>,
    /// Node ids of the papers the batch holds and of the cited papers the graph holds.
    known: BTreeSet<String>,
}
/// The reports one record admission adds to.
#[cfg(all(feature = "redb", feature = "blob"))]
struct AdmissionSinks<'a> {
    report: &'a mut medulla_ingestion_types::source_governance::GovernanceReport,
    row_versions: &'a mut medulla_ingestion_types::source_governance::RowVersionReport,
    papers: &'a mut medulla_types_contract::paper_ingest::PaperReport,
}
/// [`RecordContext`] keyed for the per-record lookups of `admit_record`.
#[cfg(all(feature = "redb", feature = "blob"))]
struct RecordLookups<'a> {
    resolved: &'a ResolvedIngestionMappings,
    policy_subject: &'a str,
    documents: &'a BTreeMap<&'a str, &'a documents::DocumentOutput>,
    held_row_versions: &'a BTreeMap<String, row_version::HeldRowVersion>,
    receipt_id: &'a str,
    receipt_digest: String,
    papers: &'a PaperLookups,
    /// The engine clock at prepare, stamped on every node of the batch (R606.2).
    ingest_time_ms: u64,
}
/// The node ids of the papers `batch` holds and of the cited papers the graph already holds, so a
/// citation of either writes no stub (MEDULLA-MEDIA-VOCAB-R002.5.3).
#[cfg(all(feature = "redb", feature = "blob"))]
async fn known_paper_nodes(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    resolved: &ResolvedIngestionMappings,
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    classes: &BTreeSet<String>,
) -> Result<BTreeSet<String>, String> {
    let mut known = BTreeSet::new();
    let mut cited = BTreeSet::new();
    for record in &batch.records {
        let Some(mapping) = resolved.entities.get(&record.mapping_reference) else {
            continue;
        };
        if !paper_ingest::is_paper(classes, &mapping.schema_mapping.ontology_class) {
            continue;
        }
        let payload = record.payload.value()?;
        if let Some(canonical_id) = payload
            .get("canonical_id")
            .and_then(serde_json::Value::as_str)
        {
            known.insert(paper_ingest::paper_node_id(canonical_id));
        }
        cited.extend(paper_ingest::cites::cited_node_ids(&payload));
    }
    for node_id in cited {
        if !known.contains(&node_id)
            && persistence
                .read_node(graph_fname, &node_id)
                .await?
                .is_some()
        {
            known.insert(node_id);
        }
    }
    Ok(known)
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn admit_records(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    authority: &CarrierAuthority,
    blob: &Arc<medulla_server_blob::blob::BlobCursors>,
    resolved: &ResolvedIngestionMappings,
    policy_subject: &str,
    context: RecordContext<'_>,
) -> Result<AdmittedRecords, String> {
    let documents: BTreeMap<&str, &documents::DocumentOutput> = context
        .documents
        .iter()
        .map(|document| (document.record_node_id.as_str(), document))
        .collect();
    let context = RecordLookups {
        resolved,
        policy_subject,
        documents: &documents,
        held_row_versions: context.held_row_versions,
        receipt_id: context.receipt_id,
        receipt_digest: context.receipt_digest,
        papers: context.papers,
        ingest_time_ms: permission_clock_ms(),
    };
    let mut extra_node_ids = BTreeSet::new();
    let mut admitted = AdmittedRecords {
        raw_admissions: Vec::with_capacity(batch.records.len()),
        relationship_raw_admissions: Vec::with_capacity(batch.relationships.len()),
        blobs: BTreeMap::new(),
        record_blobs: BTreeMap::new(),
        methods: Vec::with_capacity(batch.records.len() + 1),
        lineage: Vec::with_capacity(batch.records.len()),
        policies: Vec::with_capacity(batch.records.len() + 1),
        tombstone_count: 0,
        governance: Default::default(),
        row_versions: Default::default(),
        papers: Default::default(),
        class_reports: BTreeMap::new(),
    };
    let mut batch_raw_digests = BTreeSet::new();
    let target = BlobTarget { authority, blob };
    for record in &batch.records {
        let Some(item) = admit_record(
            ctx,
            batch,
            record,
            &target,
            &context,
            AdmissionSinks {
                report: &mut admitted.governance,
                row_versions: &mut admitted.row_versions,
                papers: &mut admitted.papers,
            },
        )?
        else {
            // Governance or a paper check refused this record: it writes nothing.
            if let Some(mapping) = resolved.entities.get(&record.mapping_reference) {
                admitted
                    .class_reports
                    .entry(normalize_label(&mapping.schema_mapping.ontology_class))
                    .or_default()
                    .refused += 1;
            }
            continue;
        };
        let deduplicated = !batch_raw_digests.insert(item.raw_digest_hex.clone());
        if let Some(mapping) = resolved.entities.get(&record.mapping_reference) {
            let class = admitted
                .class_reports
                .entry(normalize_label(&mapping.schema_mapping.ontology_class))
                .or_default();
            // A record whose raw digest repeats inside the batch is unchanged, not written.
            if deduplicated {
                class.unchanged += 1;
            } else {
                class.written += 1;
            }
        }
        admitted.raw_admissions.push(RawAdmissionReceipt {
            stream: record.stream.clone(),
            record_id: record.record_id.clone(),
            raw_digest: item.raw_digest,
            // Stable receipt semantics: this reports sharing within the
            // submitted batch. Cross-batch CAS reuse is a storage observation,
            // not mutable terminal receipt content.
            deduplicated,
        });
        admitted
            .record_blobs
            .insert(item.lineage.object_id.clone(), item.blob.clone());
        admitted
            .blobs
            .entry(item.raw_digest_hex)
            .or_insert(item.blob);
        for toc_blob in item.toc_blobs {
            admitted
                .blobs
                .entry(toc_blob.digest.clone())
                .or_insert(toc_blob);
        }
        admitted.methods.push(item.method);
        admitted.methods.extend(item.container_edge);
        // A bookmark's entity nodes and a paper's stubs are written once per batch, each with the
        // record's policy; the edges follow the nodes (MEDULLA-MEDIA-VOCAB-R001.102.2, R002.5.3).
        for (entity_id, entity_method) in item.extra_nodes {
            if extra_node_ids.insert(entity_id.clone()) {
                let mut entity_policy = item.policy.clone();
                entity_policy.policy_id = format!("policy:{entity_id}");
                entity_policy.object_id = entity_id;
                admitted.policies.push(entity_policy);
                admitted.methods.push(entity_method);
            }
        }
        admitted.methods.extend(item.extra_edges);
        // An original document's atoms commit in the same envelope as its record node; each
        // atom node takes the record's policy (MEDULLA-INGEST-WORKER-R003.3).
        if let Some(document) = context.documents.get(item.lineage.object_id.as_str()) {
            let (atom_methods, atom_node_ids) = documents::atom_methods(document)?;
            admitted.methods.extend(atom_methods);
            for atom_node_id in atom_node_ids {
                let mut atom_policy = item.policy.clone();
                atom_policy.policy_id = format!("policy:{atom_node_id}");
                atom_policy.object_id = atom_node_id;
                admitted.policies.push(atom_policy);
            }
        }
        admitted.lineage.push(item.lineage);
        admitted.policies.push(item.policy);
    }
    Ok(admitted)
}
#[cfg(all(feature = "redb", feature = "blob"))]
struct RelationshipAdmissionContext<'a, 'ctx> {
    ctx: &'a PrepareContext<'ctx>,
    batch: &'a medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    authority: &'a CarrierAuthority,
    blob: &'a Arc<medulla_server_blob::blob::BlobCursors>,
    resolved: &'a ResolvedIngestionMappings,
    policy_subject: &'a str,
    persistence: &'a dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &'a str,
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn admit_relationships(
    context: RelationshipAdmissionContext<'_, '_>,
    admitted: &mut AdmittedRecords,
) -> Result<(), String> {
    let RelationshipAdmissionContext {
        ctx,
        batch,
        authority,
        blob,
        resolved,
        policy_subject,
        persistence,
        graph_fname,
    } = context;
    let mut raw_digests = BTreeSet::new();
    let submitted: BTreeMap<_, _> = batch
        .records
        .iter()
        .map(|record| {
            let mapping = resolved
                .entities
                .get(&record.mapping_reference)
                .ok_or_else(|| {
                    "UNKNOWN_MAPPING_REFERENCE: relationship endpoint mapping was not resolved"
                        .to_string()
                })?;
            Ok((
                SourceEntityRef {
                    stream: record.stream.clone(),
                    record_id: record.record_id.clone(),
                },
                mapping.schema_mapping.ontology_class.clone(),
            ))
        })
        .collect::<Result<_, String>>()?;
    let relationship_ingest_time_ms = permission_clock_ms();
    for relationship in &batch.relationships {
        let relationship_id = canonical_relationship_id(ctx.tenant_scope, batch, relationship)?;
        let relation = resolved
            .relationships
            .get(&relationship.relation_reference)
            .ok_or_else(|| {
                "UNKNOWN_RELATIONSHIP_REFERENCE: relation was not resolved".to_string()
            })?;
        validate_relationship_endpoint(
            ctx,
            batch,
            &submitted,
            &relationship.source,
            &relation.relation.source_resource,
            persistence,
            graph_fname,
        )?;
        validate_relationship_endpoint(
            ctx,
            batch,
            &submitted,
            &relationship.target,
            &relation.relation.target_resource,
            persistence,
            graph_fname,
        )?;
        let source_id = source_node_id(
            ctx.tenant_scope,
            batch.connector.as_str(),
            relationship.source.stream.as_str(),
            &relationship.source.record_id,
        )?;
        let target_id = source_node_id(
            ctx.tenant_scope,
            batch.connector.as_str(),
            relationship.target.stream.as_str(),
            &relationship.target.record_id,
        )?;
        let raw = rmp_serde::to_vec_named(relationship)
            .map_err(|error| format!("raw source relationship encoding failed: {error}"))?;
        let raw_digest_hex = admit_raw(ctx, authority, blob, &raw)?;
        let raw_digest = Digest256::parse(&raw_digest_hex)?;
        let properties = relationship_properties(
            relationship,
            &relationship_id,
            relation,
            &raw_digest_hex,
            batch.strict_schema,
            batch.connector.as_str(),
            relationship_ingest_time_ms,
        )?;
        admitted
            .blobs
            .entry(raw_digest_hex.clone())
            .or_insert_with(|| {
                raw_blob_reference(
                    &raw_digest_hex,
                    raw.len(),
                    "application/vnd.medulla.source-relationship+msgpack",
                )
            });
        admitted
            .relationship_raw_admissions
            .push(RawRelationshipAdmissionReceipt {
                relationship_id: relationship_id.clone(),
                raw_digest,
                deduplicated: !raw_digests.insert(raw_digest_hex.clone()),
            });
        let marker_id = source_relationship_marker_id(
            ctx.tenant_scope,
            batch.connector.as_str(),
            batch.provider_checkpoint.stream.as_str(),
            &relationship_id,
        )?;
        let marker = SourceRelationshipMarker {
            node_type: "SourceRelationshipMarker".into(),
            relationship_id: relationship_id.clone(),
            source_id: source_id.clone(),
            target_id: target_id.clone(),
            relation_reference: relationship.relation_reference.clone(),
            raw_digest,
        };
        let prior = persistence
            .read_node_blocking(graph_fname, &marker_id)?
            .map(|bytes| {
                rmp_serde::from_slice::<SourceRelationshipMarker>(&bytes)
                    .map_err(|error| format!("SOURCE_RELATIONSHIP_MARKER_INVALID: {error}"))
            })
            .transpose()?;
        if let Some(prior) = prior {
            if prior != marker {
                return Err(
                    "SOURCE_RELATIONSHIP_IDENTITY_CONFLICT: relationship identity changed".into(),
                );
            }
            continue;
        }
        admitted.methods.push(Method::AddNode {
            node_id: marker_id.clone(),
            properties_msgpack: rmp_serde::to_vec_named(&marker)
                .map_err(|error| format!("source relationship marker encoding failed: {error}"))?,
        });
        admitted.methods.push(source_relationship_edge_method(
            source_id.clone(),
            target_id.clone(),
            &properties,
        )?);
        admitted.policies.push(policy(
            &marker_id,
            ctx.tenant_scope,
            policy_subject,
            relation.entry_revision,
        ));
        admitted.policies.push(policy(
            &format!("{source_id}->{target_id}"),
            ctx.tenant_scope,
            policy_subject,
            relation.entry_revision,
        ));
        admitted
            .lineage
            .push(medulla_protocol_types_result_contract::change_envelope::LineageRecord {
                lineage_id: format!("lineage:{}", relationship_lineage_digest(&relationship_id)?),
                operation: medulla_protocol_types_result_contract::change_envelope::MaterialOperation::Upsert,
                object_id: format!("{source_id}->{target_id}"),
                source_artifact_digest: raw_digest_hex,
                transform_name: "connector-manifest-resource-relation".into(),
                transform_version: relation.body_sha256.to_hex(),
                parent_content_digests: Vec::new(),
            });
    }
    Ok(())
}
/// Project a resolved source relation onto the graph's typed-edge convention.
/// `Method::AddEdge` carries the property blob; its canonical `relationship`
/// field is the relation type used by `GraphCore::typed_edges_between`. Keeping
/// this conversion at the ingestion boundary prevents callers from flattening
/// two ontology relations over the same endpoints into one untyped edge.
#[cfg(all(feature = "redb", feature = "blob"))]
fn source_relationship_edge_method(
    source_id: String,
    target_id: String,
    properties: &serde_json::Map<String, serde_json::Value>,
) -> Result<Method, String> {
    let relation_type = properties
        .get("relationship")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "SOURCE_RELATIONSHIP_SCHEMA_INVALID: missing relation type".to_string())?;
    let properties_msgpack = rmp_serde::to_vec_named(properties)
        .map_err(|error| format!("mapped source relationship encoding failed: {error}"))?;
    // The durable edge key is (source, target, relation_type). The relation
    // stays in the canonical property field consumed by that key's readers.
    debug_assert!(!relation_type.is_empty());
    Ok(Method::AddEdge {
        source_id,
        target_id,
        properties_msgpack,
    })
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_relationship_endpoint(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    submitted: &BTreeMap<SourceEntityRef, String>,
    entity: &SourceEntityRef,
    expected_type: &str,
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
) -> Result<(), String> {
    if let Some(actual_type) = submitted.get(entity) {
        return validate_relationship_endpoint_type(actual_type, expected_type, entity);
    }
    let node_id = source_node_id(
        ctx.tenant_scope,
        batch.connector.as_str(),
        entity.stream.as_str(),
        &entity.record_id,
    )?;
    let properties = persistence
        .read_node_blocking(graph_fname, &node_id)?
        .ok_or_else(|| format!("SOURCE_RELATIONSHIP_ENDPOINT_UNKNOWN: {}", entity.record_id))?;
    let properties: serde_json::Value = rmp_serde::from_slice(&properties)
        .map_err(|error| format!("SOURCE_RELATIONSHIP_ENDPOINT_INVALID: {error}"))?;
    if properties
        .get("source_tombstoned")
        .and_then(serde_json::Value::as_bool)
        == Some(true)
    {
        return Err(
            "SOURCE_RELATIONSHIP_ENDPOINT_WITHDRAWN: canonical endpoint is tombstoned".into(),
        );
    }
    let actual_type = properties
        .get("type")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            "SOURCE_RELATIONSHIP_ENDPOINT_INVALID: canonical endpoint has no type".to_string()
        })?;
    validate_relationship_endpoint_type(actual_type, expected_type, entity)
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_relationship_endpoint_type(
    actual_type: &str,
    expected_type: &str,
    entity: &SourceEntityRef,
) -> Result<(), String> {
    if actual_type == expected_type {
        Ok(())
    } else {
        Err(format!(
            "SOURCE_RELATIONSHIP_ENDPOINT_TYPE_MISMATCH: {} is {actual_type}, expected {expected_type}",
            entity.record_id
        ))
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn relationship_properties(
    relationship: &medulla_source_types_machine::source_ingestion::SourceRelationship,
    relationship_id: &str,
    resolved: &medulla_persistence_catalog_ledgers::connector_pack::ResolvedConnectorRelationshipMapping,
    raw_digest: &str,
    strict_schema: bool,
    source_system: &str,
    ingest_time_ms: u64,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let supplied = relationship
        .properties
        .as_ref()
        .map(|properties| properties.value())
        .transpose()?
        .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));
    let supplied = supplied
        .as_object()
        .ok_or_else(|| "source relationship properties must be an object".to_string())?;
    if strict_schema && !supplied.is_empty() {
        return Err(
            "SOURCE_RELATIONSHIP_SCHEMA_INVALID: manifest relation declares no property map".into(),
        );
    }
    let relation_type = if resolved.relation.lpg_rel_type.is_empty() {
        &resolved.relation.relationship
    } else {
        &resolved.relation.lpg_rel_type
    };
    let mut mapped = supplied.clone();
    mapped.insert("relationship".into(), relation_type.clone().into());
    mapped.insert("source_relationship_id".into(), relationship_id.into());
    mapped.insert(
        "source_relation_reference".into(),
        relationship.relation_reference.clone().into(),
    );
    mapped.insert("source_raw_sha256".into(), raw_digest.into());
    mapped.insert(
        "source_provenance".into(),
        serde_json::to_value(&relationship.provenance)
            .map_err(|error| format!("relationship provenance encoding failed: {error}"))?,
    );
    stamp_record(
        &mut mapped,
        &medulla_types::ingest_materialize::MaterializeStamp {
            source_system: source_system.to_string(),
            source_id: relationship_id.to_string(),
            ingest_time_ms,
        },
    );
    Ok(mapped)
}
/// The one tombstone write of a source record. The reconcile sweep
/// (MEDULLA-INGEST-WORKER-R903.2) reuses it, so a record deleted by a sweep and
/// a record withdrawn by its provider carry the same fields.
#[cfg(all(feature = "redb", feature = "blob"))]
pub(crate) fn tombstone_method(
    node_id: &str,
    reason: &str,
    checkpoint_digest: &str,
) -> Result<Method, String> {
    let updates = serde_json::json!({
        "source_tombstoned": true,
        "source_withdrawal_reason": reason,
        "source_withdrawal_checkpoint": checkpoint_digest,
    });
    Ok(Method::CompareAndSetNodeFields {
        node_id: node_id.to_string(),
        conditions_msgpack: rmp_serde::to_vec_named(&serde_json::json!({}))
            .map_err(|error| format!("source tombstone condition encoding failed: {error}"))?,
        updates_msgpack: rmp_serde::to_vec_named(&updates)
            .map_err(|error| format!("source tombstone encoding failed: {error}"))?,
    })
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn admit_tombstones(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    tombstones: &[SourceWithdrawal],
    policy_subject: &str,
    mapping_revision: u64,
    admitted: &mut AdmittedRecords,
) -> Result<(), String> {
    let checkpoint_digest = batch.provider_checkpoint.digest()?.to_hex();
    for withdrawal in tombstones {
        let node_id = source_node_id(
            ctx.tenant_scope,
            batch.connector.as_str(),
            withdrawal.entity.stream.as_str(),
            &withdrawal.entity.record_id,
        )?;
        admitted.methods.push(tombstone_method(
            &node_id,
            &withdrawal.reason,
            &checkpoint_digest,
        )?);
        admitted.policies.push(policy(
            &node_id,
            ctx.tenant_scope,
            policy_subject,
            mapping_revision,
        ));
        admitted.tombstone_count += 1;
    }
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn admit_relationship_tombstones(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    tombstones: &[PlannedRelationshipTombstone],
    policy_subject: &str,
    mapping_revision: u64,
    admitted: &mut AdmittedRecords,
) -> Result<(), String> {
    for tombstone in tombstones {
        let source_id = source_node_id(
            ctx.tenant_scope,
            batch.connector.as_str(),
            tombstone.relationship.source.stream.as_str(),
            &tombstone.relationship.source.record_id,
        )?;
        let target_id = source_node_id(
            ctx.tenant_scope,
            batch.connector.as_str(),
            tombstone.relationship.target.stream.as_str(),
            &tombstone.relationship.target.record_id,
        )?;
        let marker_id = source_relationship_marker_id(
            ctx.tenant_scope,
            batch.connector.as_str(),
            batch.provider_checkpoint.stream.as_str(),
            &tombstone.relationship.relationship_id,
        )?;
        admitted.methods.push(Method::RemoveEdge {
            source_id: source_id.clone(),
            target_id: target_id.clone(),
            relationship: None,
        });
        admitted.methods.push(Method::RemoveNode {
            node_id: marker_id.clone(),
        });
        admitted.policies.push(policy_with_operation(
            &format!("{source_id}->{target_id}"),
            ctx.tenant_scope,
            policy_subject,
            mapping_revision,
            medulla_protocol_types_result_contract::change_envelope::MaterialOperation::Delete,
        ));
        admitted.policies.push(policy_with_operation(
            &marker_id,
            ctx.tenant_scope,
            policy_subject,
            mapping_revision,
            medulla_protocol_types_result_contract::change_envelope::MaterialOperation::Delete,
        ));
    }
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn tombstone_receipts(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    tombstones: &[SourceWithdrawal],
) -> Result<Vec<SourceTombstoneReceipt>, String> {
    tombstones
        .iter()
        .map(|withdrawal| {
            Ok(SourceTombstoneReceipt {
                entity: withdrawal.entity.clone(),
                node_id: source_node_id(
                    ctx.tenant_scope,
                    batch.connector.as_str(),
                    withdrawal.entity.stream.as_str(),
                    &withdrawal.entity.record_id,
                )?,
                reason: withdrawal.reason.clone(),
            })
        })
        .collect()
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn relationship_tombstone_receipts(
    tombstones: &[PlannedRelationshipTombstone],
) -> Vec<SourceRelationshipTombstoneReceipt> {
    tombstones
        .iter()
        .map(|tombstone| SourceRelationshipTombstoneReceipt {
            relationship_id: tombstone.relationship.relationship_id.clone(),
            source: tombstone.relationship.source.clone(),
            target: tombstone.relationship.target.clone(),
            reason: tombstone.reason.clone(),
        })
        .collect()
}
#[cfg(all(feature = "redb", feature = "blob"))]
struct AdmittedRecord {
    raw_digest_hex: String,
    raw_digest: Digest256,
    blob: medulla_protocol_types_result_contract::change_envelope::BlobReference,
    /// The stored source text and table of contents of a text source
    /// (MEDULLA-DECISION-ENGINE-R153.3); empty for any other record.
    toc_blobs: Vec<medulla_protocol_types_result_contract::change_envelope::BlobReference>,
    method: Method,
    /// The `inContainer` edge of a record whose `container_id` property names a
    /// container (MEDULLA-INGEST-WORKER-R904.3).
    container_edge: Option<Method>,
    /// The entity nodes and edges of a bookmark record, or the stub nodes and `cites` edges of a paper
    /// record (MEDULLA-MEDIA-VOCAB-R001.102.2, R002.5.3).
    extra_nodes: Vec<(String, Method)>,
    extra_edges: Vec<Method>,
    lineage: medulla_protocol_types_result_contract::change_envelope::LineageRecord,
    policy: medulla_protocol_types_result_contract::change_envelope::PolicyRecord,
}
/// Where a batch's raw blobs are admitted: the carrier authority and its blob cursors.
#[cfg(all(feature = "redb", feature = "blob"))]
struct BlobTarget<'a> {
    authority: &'a CarrierAuthority,
    blob: &'a Arc<medulla_server_blob::blob::BlobCursors>,
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn admit_record(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    record: &medulla_source_types_machine::source_ingestion::SourceRecord,
    target: &BlobTarget<'_>,
    lookups: &RecordLookups<'_>,
    sinks: AdmissionSinks<'_>,
) -> Result<Option<AdmittedRecord>, String> {
    let (resolved, policy_subject) = (lookups.resolved, lookups.policy_subject);
    let AdmissionSinks {
        report,
        row_versions,
        papers,
    } = sinks;
    // Governance parses before anything is written or the node is built
    // (MEDULLA-INGEST-WORKER-R900.2): a refused record leaves no state.
    let governance = {
        let payload = record.payload.value()?;
        let outcome = payload.as_object().map_or(Ok(None), |fields| {
            governance::admit_record_governance(
                fields,
                medulla_server_api_knob_config::knob_config::knobs().ingest_retention_required,
            )
        });
        governance::count_governance(report, &outcome);
        match outcome {
            Ok(admitted) => admitted,
            Err(_) => return Ok(None),
        }
    };
    // A paper is checked before anything is written (MEDULLA-MEDIA-VOCAB-R002.5.1, R002.5.2): a
    // refused paper leaves no state and its siblings in the envelope still commit.
    let paper = match resolved.entities.get(&record.mapping_reference) {
        Some(mapping)
            if paper_ingest::is_paper(
                &lookups.papers.classes,
                &mapping.schema_mapping.ontology_class,
            ) =>
        {
            match paper_ingest::admit_paper(
                &record.payload.value()?,
                ctx.verified.tenant(),
                &lookups.papers.known,
            ) {
                Ok(mapped) => Some(mapped),
                Err(code) => {
                    papers
                        .refusals
                        .push(medulla_types_contract::paper_ingest::PaperRefusal {
                            record_id: record.record_id.clone(),
                            code: code.as_str().to_string(),
                        });
                    return Ok(None);
                }
            }
        }
        _ => None,
    };
    let raw = rmp_serde::to_vec_named(record)
        .map_err(|error| format!("raw source record encoding failed: {error}"))?;
    let BlobTarget { authority, blob } = *target;
    let node_id = source_node_id(
        ctx.tenant_scope,
        batch.connector.as_str(),
        record.stream.as_str(),
        &record.record_id,
    )?;
    // Row-version evidence is the raw blob admitted below, so the version is admitted first: a
    // replay or a refusal stores no blob (MEDULLA-INGEST-WORKER-R901.2).
    let row_version_write = {
        let payload = record.payload.value()?;
        let member = payload
            .as_object()
            .map_or(Ok(None), row_version::RowVersionMember::of_payload);
        match member {
            Err(_) => {
                row_versions.refused += 1;
                return Ok(None);
            }
            Ok(None) => None,
            Ok(Some(member)) => {
                let ids = row_version::RowVersionIds {
                    tenant: ctx.tenant_scope,
                    connector: batch.connector.as_str(),
                    stream: record.stream.as_str(),
                    node_id: &node_id,
                };
                let evidence_digest = Digest256::sha256(&raw).to_hex();
                match row_version::admit_row_version(
                    lookups.held_row_versions.get(&node_id),
                    &member,
                    &evidence_digest,
                    &ids,
                ) {
                    Err(_) => {
                        row_versions.refused += 1;
                        return Ok(None);
                    }
                    Ok(row_version::RowVersionOutcome::Replay) => return Ok(None),
                    Ok(row_version::RowVersionOutcome::First(write)) => {
                        row_versions.stored += 1;
                        Some((write, evidence_digest))
                    }
                    Ok(row_version::RowVersionOutcome::Supersedes(write)) => {
                        row_versions.superseded += 1;
                        Some((write, evidence_digest))
                    }
                }
            }
        }
    };
    let raw_digest_hex = admit_raw(ctx, authority, blob, &raw)?;
    if row_version_write
        .as_ref()
        .is_some_and(|(_, evidence_digest)| *evidence_digest != raw_digest_hex)
    {
        return Err("ROW_VERSION_INVALID: the evidence digest is not the stored blob".into());
    }
    let raw_digest = Digest256::parse(&raw_digest_hex)?;
    let mapping = resolved
        .entities
        .get(&record.mapping_reference)
        .ok_or_else(|| "UNKNOWN_MAPPING_REFERENCE: record mapping was not resolved".to_string())?;
    let mut properties = mapped_properties(
        record,
        &mapping.schema_mapping.ontology_class,
        &mapping.schema_mapping.fields,
        &mapping.schema_mapping.datatypes,
        &record.mapping_reference,
        &raw_digest_hex,
        batch.strict_schema,
    )?;
    stamp_record(
        &mut properties,
        &medulla_types::ingest_materialize::MaterializeStamp {
            source_system: record.provenance.connector.as_str().to_string(),
            source_id: record.record_id.clone(),
            ingest_time_ms: lookups.ingest_time_ms,
        },
    );
    // A bookmark record is the `bookmark:<record_key>` node; its envelope keys replace the mapped
    // ones and `raw` is not stored (MEDULLA-MEDIA-VOCAB-R001.102.2).
    let bookmark = if mapping
        .schema_mapping
        .ontology_class
        .trim_start_matches(':')
        == bookmark::BOOKMARK_CLASS
    {
        Some(bookmark::map_bookmark(
            &record.payload.value()?,
            record.stream.as_str(),
            lookups.receipt_id,
            &lookups.receipt_digest,
        )?)
    } else {
        None
    };
    let (node_id, extra_nodes, extra_edges) = match (bookmark, paper) {
        (Some(mapped), _) => {
            properties.remove("raw");
            properties.extend(mapped.properties);
            (mapped.node_id, mapped.entities, mapped.edges)
        }
        (None, Some(mapped)) => {
            properties.extend(mapped.properties);
            (mapped.node_id, mapped.stubs, mapped.edges)
        }
        (None, None) => (node_id, Vec::new(), Vec::new()),
    };
    let toc_blobs = stage_source_toc(ctx, authority, blob, record, &node_id, &mut properties)?;
    // An original document carries its signature and first-indexed version; a near duplicate
    // carries neither (MEDULLA-INGEST-WORKER-R702.3).
    if let Some((write, _)) = row_version_write {
        properties.insert(row_version::ROW_VERSION_PROPERTY.into(), write.row_version);
        if let Some(superseded) = write.superseded_digest {
            properties.insert(
                row_version::SUPERSEDED_DIGEST_PROPERTY.into(),
                serde_json::Value::String(superseded),
            );
        }
    }
    if let Some(document) = lookups.documents.get(node_id.as_str()) {
        // A document read from a blob carries the SHA-256 of the file's own bytes
        // (MEDULLA-INGEST-WORKER-R700.6), not the digest of the stored record.
        if let Some(file_sha256) = document.file_sha256 {
            properties.insert("source_raw_sha256".into(), file_sha256.to_hex().into());
        }
        // The text state, the owner and the chunk count are what a later `derived_fragments`
        // batch checks and extends (MEDULLA-INGEST-WORKER-R922.3).
        properties.insert(
            medulla_types::tenant_identity::NODE_TENANT_PROPERTY.into(),
            ctx.tenant_scope.into(),
        );
        properties.insert(
            "text_state".into(),
            medulla_types_contract::transition_refused::MachineState::stored(document.text_state)
                .into(),
        );
        properties.insert("chunk_count".into(), document.chunk_count.into());
        if !document.visual_units.is_empty() {
            properties.insert(
                "visual_units".into(),
                serde_json::to_value(&document.visual_units)
                    .map_err(|error| format!("visual units encoding failed: {error}"))?,
            );
        }
        if document.dedup == documents::DedupOutcome::Original {
            properties.insert(
                "minhash_signature".into(),
                serde_json::json!(document.signature),
            );
            properties.insert(
                "minhash_first_version".into(),
                serde_json::json!(document.first_version),
            );
        }
    }
    if let Some(governance) = &governance {
        for (key, value) in &governance.properties {
            properties.insert((*key).into(), value.clone());
        }
    }
    let container_edge = match properties
        .get("container_id")
        .and_then(serde_json::Value::as_str)
    {
        Some(container_id) => Some(containers::in_container_edge(
            &node_id,
            &containers::record_container_node_id(
                ctx.tenant_scope,
                batch.connector.as_str(),
                container_id,
            )?,
        )?),
        None => None,
    };
    let method = Method::AddNode {
        node_id: node_id.clone(),
        properties_msgpack: rmp_serde::to_vec_named(&properties)
            .map_err(|error| format!("mapped source properties encoding failed: {error}"))?,
    };
    let lineage = medulla_protocol_types_result_contract::change_envelope::LineageRecord {
        lineage_id: format!("lineage:{}", short_digest(&node_id)?),
        operation:
            medulla_protocol_types_result_contract::change_envelope::MaterialOperation::Upsert,
        object_id: node_id.clone(),
        source_artifact_digest: raw_digest_hex.clone(),
        transform_name: "connector-manifest-schema-mapping".into(),
        transform_version: mapping.body_sha256.to_hex(),
        parent_content_digests: Vec::new(),
    };
    let mut policy = policy(
        &node_id,
        ctx.tenant_scope,
        policy_subject,
        mapping.entry_revision,
    );
    if let Some(governance) = governance {
        policy.classification = governance.classification.into();
        policy.retention_policy = governance.retention_policy;
        policy.legal_hold = governance.legal_hold;
        policy.subject_set_digest = governance.subject_set_digest;
    }
    Ok(Some(AdmittedRecord {
        raw_digest_hex: raw_digest_hex.clone(),
        raw_digest,
        blob: raw_blob_reference(
            &raw_digest_hex,
            raw.len(),
            "application/vnd.medulla.source-record+msgpack",
        ),
        toc_blobs,
        method,
        container_edge,
        extra_nodes,
        extra_edges,
        lineage,
        policy,
    }))
}
/// Content-addressed store for the text and table blobs of one text source.
#[cfg(all(feature = "redb", feature = "blob"))]
struct TocBlobSink<'a, 'ctx> {
    ctx: &'a PrepareContext<'ctx>,
    authority: &'a CarrierAuthority,
    blob: &'a Arc<medulla_server_blob::blob::BlobCursors>,
    refs: Vec<medulla_protocol_types_result_contract::change_envelope::BlobReference>,
}
#[cfg(all(feature = "redb", feature = "blob"))]
impl medulla_document::toc::TocSink for TocBlobSink<'_, '_> {
    fn put(&mut self, bytes: &[u8]) -> Result<String, String> {
        let digest = admit_raw(self.ctx, self.authority, self.blob, bytes)?;
        // The text is stored first, the table second (`build_and_store_toc`).
        let media_type = if self.refs.is_empty() {
            "text/plain; charset=utf-8"
        } else {
            "application/vnd.medulla.source-toc+json"
        };
        self.refs
            .push(raw_blob_reference(&digest, bytes.len(), media_type));
        Ok(digest)
    }
}
/// MEDULLA-DECISION-ENGINE-R153.3: a record whose payload carries a string
/// `source_text` is a text source. Its text and its line-numbered table of
/// contents are admitted as content-addressed blobs, and the document node
/// names them (`toc_digest`, `source_digest`) and the revision they belong to
/// (the graph version this batch commits). Any other record is untouched.
#[cfg(all(feature = "redb", feature = "blob"))]
fn stage_source_toc(
    ctx: &PrepareContext<'_>,
    authority: &CarrierAuthority,
    blob: &Arc<medulla_server_blob::blob::BlobCursors>,
    record: &medulla_source_types_machine::source_ingestion::SourceRecord,
    document_id: &str,
    properties: &mut serde_json::Map<String, serde_json::Value>,
) -> Result<Vec<medulla_protocol_types_result_contract::change_envelope::BlobReference>, String> {
    let payload = record.payload.value()?;
    let Some(text) = payload
        .as_object()
        .and_then(|fields| {
            fields.get(medulla_decision_statistical_types::source_toc::SOURCE_TEXT_FIELD)
        })
        .and_then(|value| value.as_str())
    else {
        return Ok(Vec::new());
    };
    let mut sink = TocBlobSink {
        ctx,
        authority,
        blob,
        refs: Vec::new(),
    };
    let staged = medulla_document::toc::build_and_store_toc(
        &mut sink,
        document_id,
        ctx.graph_version.saturating_add(1),
        text.as_bytes(),
        medulla_server_api_knob_config::knob_config::knobs().toc_line_index_stride,
    )?;
    for (key, value) in staged.node_properties() {
        properties.insert(key.into(), value);
    }
    Ok(sink.refs)
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn admit_raw(
    ctx: &PrepareContext<'_>,
    authority: &CarrierAuthority,
    blob: &Arc<medulla_server_blob::blob::BlobCursors>,
    raw: &[u8],
) -> Result<String, String> {
    let (raw_digest_hex, _was_new) = blob.store.put_chunk(raw)?;
    // Admission precedes mapping/graph commit by design. The owner-scoped
    // holder is set-like, so transport retries do not leak refcounts. The
    // holder change and its native receipt commit in one blob-owner WTX.
    let holder = medulla_server_blob::blob::store::HolderChange::owner_acquire(
        &raw_digest_hex,
        authority.owner_scope(),
    )?;
    let blob_method = Method::BlobRef {
        digest: raw_digest_hex.clone(),
    };
    // The blob-owner scope version is engine-owned: a concurrent ingest that
    // advanced it between the compile and the commit is a WRITE_CONFLICT to
    // retry with a fresh compile, never a refusal of this batch. The holder
    // change is set-like, so a retry acquires nothing twice.
    const MAX_ATTEMPTS: usize = 4;
    let mut attempt = 1;
    loop {
        let (holder_batch, admitted_at_ms) = medulla_server_ops::api::ingest::compile_blob_batch(
            blob.store.as_ref(),
            ctx.request_id,
            authority,
            &blob_method,
        )?;
        match blob
            .store
            .holder_batch(&holder, &holder_batch, admitted_at_ms)
        {
            Err(error) if error.contains("WRITE_CONFLICT:") && attempt < MAX_ATTEMPTS => {
                attempt += 1;
            }
            other => {
                other?;
                return Ok(raw_digest_hex);
            }
        }
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn raw_blob_reference(
    raw_digest: &str,
    length: usize,
    media_type: &str,
) -> medulla_protocol_types_result_contract::change_envelope::BlobReference {
    medulla_protocol_types_result_contract::change_envelope::BlobReference {
        blob_id: format!("raw:{raw_digest}"),
        operation:
            medulla_protocol_types_result_contract::change_envelope::MaterialOperation::Upsert,
        digest_algorithm: "sha256".into(),
        digest: raw_digest.into(),
        media_type: media_type.into(),
        length: length as u64,
    }
}
/// The raw admissions a batch's receipt reports: its records and its relationships.
#[cfg(all(feature = "redb", feature = "blob"))]
struct ReceiptReports<'a> {
    governance: medulla_ingestion_types::source_governance::GovernanceReport,
    row_versions: medulla_ingestion_types::source_governance::RowVersionReport,
    papers: &'a medulla_types_contract::paper_ingest::PaperReport,
    documents: medulla_source_types_machine::source_document::DocumentReport,
    visual: Vec<medulla_source_types_machine::source_document::DocumentVisualUnits>,
}
#[cfg(all(feature = "redb", feature = "blob"))]
struct RawAdmissions<'a> {
    records: &'a [RawAdmissionReceipt],
    relationships: &'a [RawRelationshipAdmissionReceipt],
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn receipt_method(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    batch_id: &str,
    resolved: &ResolvedIngestionMappings,
    reconciliation: &ReconciliationPlan,
    admissions: &RawAdmissions<'_>,
    reports: ReceiptReports<'_>,
    embedding_set: &medulla_h_ingest_repository::ingestion_admission::EmbeddingSet,
) -> Result<Method, String> {
    let ReceiptReports {
        governance,
        row_versions,
        papers,
        documents,
        visual,
    } = reports;
    let RawAdmissions {
        records: raw_admissions,
        relationships: relationship_raw_admissions,
    } = admissions;
    let properties = serde_json::json!({
        "type": "SourceIngestionReceipt",
        "connector": batch.connector.as_str(),
        "mode": batch.mode,
        "mappings": resolved.receipts,
        "raw_admissions": raw_admissions,
        "relationship_raw_admissions": relationship_raw_admissions,
        "checkpoint": batch.provider_checkpoint,
        "checkpoint_digest": batch.provider_checkpoint.digest()?.to_hex(),
        "content_hash": batch.provider_checkpoint.content_hash,
        "live_set_digest": reconciliation.live_set_digest,
        "relationship_live_set_digest": reconciliation.relationship_live_set_digest,
        "withdrawals": reconciliation.tombstones,
        "relationship_tombstones": relationship_tombstone_receipts(&reconciliation.relationship_tombstones),
        "governance": governance,
        "row_versions": row_versions,
        "documents": documents,
        "visual": visual,
        "papers": papers,
        "column_exclusions": embedding_set.exclusions,
        "embedding_set": embedding_set.entries,
        "record_count": raw_admissions.len(),
        "relationship_count": batch.relationships.len(),
        "tombstoned_count": reconciliation.tombstones.len(),
        "relationship_tombstoned_count": reconciliation.relationship_tombstones.len(),
        "affected_count": raw_admissions.len() + batch.relationships.len() + reconciliation.tombstones.len() + reconciliation.relationship_tombstones.len(),
    });
    Ok(Method::AddNode {
        node_id: batch_id.into(),
        properties_msgpack: rmp_serde::to_vec_named(&properties)
            .map_err(|error| format!("source ingestion receipt encoding failed: {error}"))?,
    })
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn compile_mutation(
    ctx: &PrepareContext<'_>,
    batch_id: &str,
    methods: Vec<Method>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatch, String> {
    medulla_server_api::batch_compile::GraphWriteScope {
        request_id: ctx.request_id,
        graph_name: ctx.graph_name,
        tenant_scope: ctx.tenant_scope,
        verified: ctx.verified,
        graph_version: ctx.graph_version,
        placement_epoch: ctx.placement_epoch,
        fencing_token: ctx.fencing_token,
    }
    .compile(batch_id, methods)
}
#[cfg(all(feature = "redb", feature = "blob"))]
struct EnvelopeContents {
    batch_digest: Digest256,
    mutation: medulla_protocol_types::mutation_batch::MutationBatch,
    blobs: BTreeMap<String, medulla_protocol_types_result_contract::change_envelope::BlobReference>,
    policies: Vec<medulla_protocol_types_result_contract::change_envelope::PolicyRecord>,
    lineage: Vec<medulla_protocol_types_result_contract::change_envelope::LineageRecord>,
    mapping_revision: u64,
    /// The stream's live-set marker id: the content-version object every batch
    /// to this stream advances.
    stream_object_id: String,
    previous_stream_digest: Option<String>,
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn build_envelope(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    batch_id: &str,
    contents: EnvelopeContents,
) -> Result<medulla_protocol_types::change_envelope::ChangeEnvelope, String> {
    let envelope = assemble_envelope(batch, batch_id, contents)?;
    envelope.validate()?;
    Ok(envelope)
}
/// The envelope of a batch before it is validated. A quarantine takes it to drop the
/// batch's features first: they name records the quarantine never writes, so they carry no
/// policy and would refuse validation (MEDULLA-INGEST-WORKER-R003.10.1).
#[cfg(all(feature = "redb", feature = "blob"))]
fn assemble_envelope(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    batch_id: &str,
    contents: EnvelopeContents,
) -> Result<medulla_protocol_types::change_envelope::ChangeEnvelope, String> {
    let EnvelopeContents {
        batch_digest,
        mutation,
        blobs,
        policies,
        lineage,
        mapping_revision,
        stream_object_id,
        previous_stream_digest,
    } = contents;
    let checkpoint_digest = batch.provider_checkpoint.digest()?;
    let expected_previous = batch
        .expected_previous_checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.digest())
        .transpose()?;
    let envelope = medulla_protocol_types::change_envelope::ChangeEnvelope {
        schema_version: medulla_protocol_types::change_envelope::CHANGE_ENVELOPE_VERSION,
        envelope_id: batch_id.into(),
        mutation,
        content_version: medulla_protocol_types_result_contract::change_envelope::ContentVersion {
            object_id: stream_object_id,
            digest_algorithm: "sha256".into(),
            digest: batch_digest.to_hex(),
            previous_digest: previous_stream_digest,
            source_version:
                medulla_protocol_types_result_contract::change_envelope::ContentVersionPosition::Opaque {
                    version_type: "source-cursor-sha256".into(),
                    value: checkpoint_digest.to_hex(),
                },
        },
        cursor: Some(medulla_protocol_types_result_contract::change_envelope::ChangeCursor {
            source: format!(
                "{}:{}",
                batch.connector.as_str(),
                batch.provider_checkpoint.stream.as_str()
            ),
            partition: String::new(),
            position: medulla_protocol_types_result_contract::change_envelope::CursorPosition::Opaque {
                cursor_type: "source-cursor-sha256".into(),
                value: checkpoint_digest.to_hex(),
            },
            expected_previous: expected_previous.map(|digest| {
                medulla_protocol_types_result_contract::change_envelope::CursorPosition::Opaque {
                    cursor_type: "source-cursor-sha256".into(),
                    value: digest.to_hex(),
                }
            }),
        }),
        blobs: blobs.into_values().collect(),
        features: batch
            .features
            .iter()
            .map(
                |feature| medulla_protocol_types_result_contract::change_envelope::FeatureRecord {
                    feature_id: feature.feature_id.clone(),
                    operation: medulla_protocol_types_result_contract::change_envelope::MaterialOperation::Upsert,
                    object_id: feature.object_id.clone(),
                    kind: feature.kind.clone(),
                    value_msgpack: feature.value_msgpack.clone(),
                    model_version: feature.model_version.clone(),
                },
            )
            .collect(),
        evidence: Vec::new(),
        policies,
        lineage,
        privacy: medulla_protocol_types_result_contract::change_envelope::PrivacyAttestation {
            policy_version: format!("connector-pack-revision-{mapping_revision}"),
            sanitizer_version: "source-ingestion-v1".into(),
            sanitized_payload_digest: batch_digest.to_hex(),
        },
        material_class: medulla_protocol_types::change_envelope::MaterialClass::Attested,
        commit_seq: None,
        commit_descriptor_ref: None,
    };
    Ok(envelope)
}
/// Slim build (no `redb`+`blob`): `prepare` above refuses every request, so no
/// `PreparedSourceIngestion` is ever produced and this is unreachable in practice.
/// It still refuses by the same code rather than panicking, and it exists so the
/// shared dispatch route compiles identically in every feature profile.
#[cfg(not(all(feature = "redb", feature = "blob")))]
pub fn finish(_prepared: PreparedSourceIngestion, response: Response) -> Response {
    Response::err(
        response.id,
        "SOURCE_INGESTION_UNAVAILABLE: native source ingestion requires redb and blob support",
    )
}
#[cfg(all(feature = "redb", feature = "blob"))]
impl PreparedSourceIngestion {
    /// The nodes whose stored entailments the receipt counts (MEDULLA-INGEST-WORKER-R921.6).
    pub fn entailment_focus(&self) -> &[String] {
        &self.entailment_focus
    }

    /// The chunks of the documents the batch stored as originals (MEDULLA-INGEST-WORKER-R921.4).
    pub fn new_chunks(&self) -> &[String] {
        &self.new_chunks
    }

    /// Record the entailments of the batch's focus nodes on the receipt: the count after the
    /// commit, or `0` and `pending` while the graph's entailments are stale
    /// (MEDULLA-INGEST-WORKER-R921.8).
    pub fn record_entailments(&mut self, entailed: u64, pending: bool) {
        self.facts.admission.entailed = entailed;
        self.facts.admission.entailments_pending = pending;
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn finish(prepared: PreparedSourceIngestion, response: Response) -> Response {
    let response_id = response.id;
    if let Some(refusal) = response.refusal_text() {
        return Response::err(response_id, refusal);
    }
    let applied = match response.result {
        Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice::<
            medulla_protocol_types_result_contract::result_contract::transactions::ChangeEnvelopeApplied,
        >(&bytes)
        .map_err(|error| format!("invalid native ingestion commit result: {error}")),
        // `ApplyChangeEnvelope` declares a JSON result (F3d); a served commit
        // answers in that form (MEDULLA-TYPED-PACKS-R101.9 regression test).
        Some(ResultPayload::Json(value)) => serde_json::from_value::<
            medulla_protocol_types_result_contract::result_contract::transactions::ChangeEnvelopeApplied,
        >(value)
        .map_err(|error| format!("invalid native ingestion commit result: {error}")),
        _ => Err("native ingestion commit returned no typed result".into()),
    };
    let applied = match applied {
        Ok(applied) => applied,
        Err(error) => return Response::err(response_id, error),
    };
    let disposition = if applied.commit.replayed {
        SourceIngestionDisposition::Replayed
    } else {
        SourceIngestionDisposition::Committed
    };
    let outcome = match prepared.quarantine.clone() {
        // A drifted delivery is refused with its report; the dead-letter item is committed.
        Some(receipt)
            if receipt.reason
                == medulla_source_types_machine::source_document::QuarantineReason::SchemaDrift =>
        {
            Err(format!(
                "{}: {}",
                medulla_types_contract::contract::ServerErrorCode::SchemaDriftQuarantined.as_str(),
                serde_json::to_string(&prepared.drift)
                    .unwrap_or_else(|_| receipt.source_digest.to_hex())
            ))
        }
        Some(receipt) => Ok(SourceIngestionOutcome::Quarantined(Box::new(receipt))),
        None => build_terminal_receipt(prepared, disposition)
            .map(|receipt| SourceIngestionOutcome::Accepted(Box::new(receipt))),
    };
    match outcome {
        Ok(outcome) => Response::ok(
            response_id,
            ResultPayload::of::<
                medulla_protocol_types_result_contract::result_contract::ingestion::SourceIngest,
            >(outcome),
        ),
        Err(error) => Response::err(response_id, error),
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn build_terminal_receipt(
    prepared: PreparedSourceIngestion,
    disposition: SourceIngestionDisposition,
) -> Result<SourceIngestionReceipt, String> {
    let accepted_checkpoint_digest = prepared.accepted_checkpoint.digest()?;
    let raw_admissions =
        medulla_types_contract::contract::BoundedVec::new(prepared.raw_admissions)?;
    let relationship_raw_admissions =
        medulla_types_contract::contract::BoundedVec::new(prepared.relationship_raw_admissions)?;
    let mappings = medulla_types_contract::contract::BoundedVec::new(prepared.mappings)?;
    let tombstones = medulla_types_contract::contract::BoundedVec::new(prepared.tombstones)?;
    let relationship_tombstones =
        medulla_types_contract::contract::BoundedVec::new(prepared.relationship_tombstones)?;
    let stream_object_id = prepared.envelope.content_version.object_id.clone();
    let previous_content_digest = prepared
        .envelope
        .content_version
        .previous_digest
        .as_deref()
        .map(Digest256::parse)
        .transpose()?;
    let receipt_digest = Digest256::framed(
        b"eg/source-ingestion-receipt/v4",
        &[
            prepared.batch_digest.as_bytes(),
            stream_object_id.as_bytes(),
            previous_content_digest
                .as_ref()
                .map(|digest| digest.as_bytes().as_slice())
                .unwrap_or(&[]),
            &receipt_bytes(&prepared.mode)?,
            &receipt_bytes(&mappings)?,
            &receipt_bytes(&raw_admissions)?,
            &receipt_bytes(&relationship_raw_admissions)?,
            &receipt_bytes(&tombstones)?,
            &receipt_bytes(&relationship_tombstones)?,
            &receipt_bytes(&prepared.governance)?,
            accepted_checkpoint_digest.as_bytes(),
            prepared
                .accepted_checkpoint
                .content_hash
                .as_ref()
                .map(|digest| digest.as_bytes().as_slice())
                .unwrap_or(&[]),
            prepared
                .live_set_digest
                .as_ref()
                .map(|digest| digest.as_bytes().as_slice())
                .unwrap_or(&[]),
            prepared
                .relationship_live_set_digest
                .as_ref()
                .map(|digest| digest.as_bytes().as_slice())
                .unwrap_or(&[]),
            &prepared.affected_count.to_be_bytes(),
            &prepared.relationship_count.to_be_bytes(),
            &prepared.tombstoned_count.to_be_bytes(),
            &prepared.relationship_tombstoned_count.to_be_bytes(),
            prepared.committed_graph_version.to_be_bytes().as_slice(),
        ],
    )?;
    Ok(SourceIngestionReceipt {
        receipt_id: format!("source-ingest:{}", prepared.batch_digest.to_hex()),
        disposition,
        mode: prepared.mode,
        batch_digest: prepared.batch_digest,
        mappings,
        raw_admissions,
        relationship_raw_admissions,
        tombstones,
        relationship_tombstones,
        content_hash: prepared.accepted_checkpoint.content_hash,
        accepted_checkpoint: prepared.accepted_checkpoint,
        accepted_checkpoint_digest,
        live_set_digest: prepared.live_set_digest,
        relationship_live_set_digest: prepared.relationship_live_set_digest,
        affected_count: prepared.affected_count,
        relationship_count: prepared.relationship_count,
        tombstoned_count: prepared.tombstoned_count,
        relationship_tombstoned_count: prepared.relationship_tombstoned_count,
        governance: prepared.governance,
        row_versions: prepared.row_versions,
        documents: prepared.documents,
        visual: prepared.visual,
        papers: prepared.papers,
        facts: prepared.facts,
        access: prepared.access,
        reconcile: prepared.reconcile,
        containers: prepared.containers,
        transcript: prepared.transcript,
        report: if prepared.class_reports.is_empty() {
            medulla_types::ingest_materialize::IngestBatchReport {
                written: prepared
                    .affected_count
                    .saturating_add(prepared.relationship_count),
                unchanged: 0,
                refused: prepared.governance.refused,
            }
        } else {
            // Nodes and edges committed, records found unchanged, items refused (R606.5).
            let classes = medulla_types::ingest_materialize::IngestBatchReport::sum(
                prepared.class_reports.values(),
            );
            medulla_types::ingest_materialize::IngestBatchReport {
                written: classes.written.saturating_add(prepared.relationship_count),
                unchanged: classes.unchanged,
                refused: classes.refused.max(prepared.governance.refused),
            }
        },
        classes: medulla_types_contract::contract::BoundedVec::new(
            prepared
                .class_reports
                .iter()
                .map(
                    |(label, report)| medulla_types::ingest_materialize::ClassReport {
                        ontology_class: label.clone(),
                        report: *report,
                    },
                )
                .collect(),
        )?,
        committed_graph_version: prepared.committed_graph_version,
        drift: prepared.drift,
        column_exclusions: prepared.embedding_set.exclusions,
        embedding_set: prepared.embedding_set.entries,
        stream_object_id,
        previous_content_digest,
        receipt_digest,
    })
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn receipt_bytes(value: &impl serde::Serialize) -> Result<Vec<u8>, String> {
    rmp_serde::to_vec_named(value)
        .map_err(|error| format!("source ingestion receipt encoding failed: {error}"))
}
/// The id of the quarantine node of one batch (MEDULLA-INGEST-WORKER-R003.10.1).
#[cfg(all(feature = "redb", feature = "blob"))]
pub(super) fn quarantine_node_id(
    tenant: &str,
    connector: &str,
    stream: &str,
    batch_id: &str,
) -> Result<String, String> {
    Ok(Digest256::framed(
        b"eg/source-quarantine/v1",
        &[
            tenant.as_bytes(),
            connector.as_bytes(),
            stream.as_bytes(),
            batch_id.as_bytes(),
        ],
    )?
    .to_hex())
}
/// Everything the quarantine envelope of one batch is built from.
#[cfg(all(feature = "redb", feature = "blob"))]
struct QuarantineInputs<'a> {
    batch: &'a medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    batch_digest: Digest256,
    batch_id: &'a str,
    error: &'a DocumentIngestError,
    mapping_revision: u64,
    /// The parked `DeadLetterItem` of a drift quarantine (MEDULLA-TYPED-PACKS-R715).
    dead_letter: Option<serde_json::Value>,
    /// The `DriftEvidenceRecord` of a drift quarantine: the report and inferred shape of each
    /// quarantined stream (MEDULLA-TYPED-PACKS-R806).
    drift_evidence: Option<serde_json::Value>,
    /// The stream's live-set marker id; the content version is keyed by it.
    stream_object_id: String,
    previous_stream_digest: Option<String>,
    /// The stream's accepted checkpoint, unchanged by this batch; `None` for the first batch.
    prior_accepted_checkpoint: Option<SourceCheckpoint>,
    committed_graph_version: u64,
}
#[cfg(all(feature = "redb", feature = "blob"))]
impl PreparedSourceIngestion {
    /// A prepared batch that carries only its quarantine receipt: no records, no
    /// tombstones and no accepted checkpoint (MEDULLA-INGEST-WORKER-R003.10.1).
    fn quarantined(
        envelope: medulla_protocol_types::change_envelope::ChangeEnvelope,
        batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
        batch_digest: Digest256,
        receipt: QuarantineReceipt,
    ) -> Self {
        Self {
            entailment_focus: Vec::new(),
            new_chunks: Vec::new(),
            envelope,
            batch_digest,
            mode: batch.mode,
            mappings: Vec::new(),
            raw_admissions: Vec::new(),
            relationship_raw_admissions: Vec::new(),
            tombstones: Vec::new(),
            relationship_tombstones: Vec::new(),
            class_reports: BTreeMap::new(),
            accepted_checkpoint: batch.provider_checkpoint.clone(),
            live_set_digest: None,
            relationship_live_set_digest: None,
            affected_count: 0,
            relationship_count: 0,
            tombstoned_count: 0,
            relationship_tombstoned_count: 0,
            governance: Default::default(),
            row_versions: Default::default(),
            documents: Default::default(),
            visual: Vec::new(),
            papers: Default::default(),
            facts: Default::default(),
            access: None,
            reconcile: None,
            containers: None,
            transcript: None,
            committed_graph_version: receipt.committed_graph_version,
            quarantine: Some(receipt),
            drift: Vec::new(),
            embedding_set: Default::default(),
        }
    }
}
/// The quarantine envelope of one batch (MEDULLA-INGEST-WORKER-R003.10.1): one
/// `SourceQuarantine` node holding restricted evidence only (reason, rule id,
/// source digest, mapping revision, replay disposition and the prior accepted
/// checkpoint). It carries no cursor, no feature, no blob and no lineage, so no
/// projection, source marker or checkpoint moves. Source text is never stored.
#[cfg(all(feature = "redb", feature = "blob"))]
fn quarantine_prepared(
    scope: medulla_server_api::batch_compile::GraphWriteScope<'_>,
    inputs: QuarantineInputs<'_>,
) -> Result<PreparedSourceIngestion, String> {
    let QuarantineInputs {
        batch,
        batch_digest,
        batch_id,
        error,
        mapping_revision,
        dead_letter,
        drift_evidence,
        stream_object_id,
        previous_stream_digest,
        prior_accepted_checkpoint,
        committed_graph_version,
    } = inputs;
    let tenant = scope.tenant_scope;
    let node_id = quarantine_node_id(
        tenant,
        batch.connector.as_str(),
        batch.provider_checkpoint.stream.as_str(),
        batch_id,
    )?;
    let reason = error.quarantine_reason();
    let replay = ReplayDisposition::Replayable;
    let mut properties = serde_json::json!({
        "type": "SourceQuarantine",
        "reason": reason,
        "rule_id": error.rule_id(),
        "source_digest": batch_digest.to_hex(),
        "mapping_revision": mapping_revision.to_string(),
        "replay": replay,
        "prior_accepted_checkpoint": prior_accepted_checkpoint,
    });
    if let (Some(item), Some(map)) = (dead_letter, properties.as_object_mut()) {
        map.insert("dead_letter".into(), item);
    }
    // A drift quarantine is owned by its tenant and keeps the evidence the served repair
    // methods derive their candidate from (MEDULLA-TYPED-PACKS-R806).
    if let (Some(evidence), Some(map)) = (drift_evidence, properties.as_object_mut()) {
        map.insert("tenant_id".into(), serde_json::json!(tenant));
        map.insert(
            medulla_source_types_machine::schema_drift_methods::DRIFT_EVIDENCE_PROPERTY.into(),
            evidence,
        );
    }
    if let Some(map) = properties.as_object_mut() {
        for (key, value) in permissions::restricted_read_access(
            medulla_source_types_machine::source_document::QUARANTINE_READ_ACTION,
        ) {
            map.insert(key.into(), value);
        }
    }
    let mutation = scope.compile(
        batch_id,
        vec![Method::AddNode {
            node_id: node_id.clone(),
            properties_msgpack: receipt_bytes(&properties)?,
        }],
    )?;
    let subject = policy_subject(tenant)?;
    let policies = vec![
        policy(&stream_object_id, tenant, &subject, mapping_revision),
        policy(&node_id, tenant, &subject, mapping_revision),
    ];
    let mut envelope = assemble_envelope(
        batch,
        batch_id,
        EnvelopeContents {
            batch_digest,
            mutation,
            blobs: BTreeMap::new(),
            policies,
            lineage: Vec::new(),
            mapping_revision,
            stream_object_id,
            previous_stream_digest,
        },
    )?;
    envelope.cursor = None;
    envelope.features.clear();
    envelope.validate()?;
    let receipt = QuarantineReceipt {
        reason,
        rule_id: error.rule_id().to_string(),
        source_digest: batch_digest,
        mapping_revision: mapping_revision.to_string(),
        restricted_evidence_ref: format!("quarantine:{node_id}"),
        replay,
        prior_accepted_checkpoint,
        committed_graph_version,
    };
    Ok(PreparedSourceIngestion::quarantined(
        envelope,
        batch,
        batch_digest,
        receipt,
    ))
}
/// Read the stream's marker and content version, then build the quarantine.
#[cfg(all(feature = "redb", feature = "blob"))]
#[allow(clippy::too_many_arguments)]
async fn prepare_quarantine(
    ctx: &PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    batch_digest: Digest256,
    batch_id: &str,
    persistence: &dyn medulla_server_api::api::persistence::PersistenceBackend,
    graph_fname: &str,
    error: &DocumentIngestError,
    mapping_revision: u64,
    dead_letter: Option<serde_json::Value>,
    drift_evidence: Option<serde_json::Value>,
) -> Result<PreparedSourceIngestion, String> {
    let stream_object_id = source_marker_id(ctx.tenant_scope, batch)?;
    let prior_accepted_checkpoint = persistence
        .read_node(graph_fname, &stream_object_id)
        .await?
        .map(|bytes| {
            rmp_serde::from_slice::<SourceLiveSetMarker>(&bytes)
                .map_err(|error| format!("SOURCE_RECONCILIATION_MARKER_INVALID: {error}"))
        })
        .transpose()?
        .map(|marker| marker.checkpoint);
    let previous_stream_digest = persistence
        .read_content_version(graph_fname, ctx.tenant_scope, &stream_object_id)
        .await?
        .map(|version| version.digest);
    quarantine_prepared(
        medulla_server_api::batch_compile::GraphWriteScope {
            request_id: ctx.request_id,
            graph_name: ctx.graph_name,
            tenant_scope: ctx.tenant_scope,
            verified: ctx.verified,
            graph_version: ctx.graph_version,
            placement_epoch: ctx.placement_epoch,
            fencing_token: ctx.fencing_token,
        },
        QuarantineInputs {
            batch,
            batch_digest,
            batch_id,
            error,
            mapping_revision,
            dead_letter,
            drift_evidence,
            stream_object_id,
            previous_stream_digest,
            prior_accepted_checkpoint,
            committed_graph_version: ctx.graph_version.saturating_add(1),
        },
    )
}
/// The stored quarantine receipt of a replayed batch, or `None` when the stored
/// envelope is an accepted batch (MEDULLA-INGEST-WORKER-R003.11). The replay
/// reads the evidence node the first attempt committed and never resets the
/// source checkpoint.
#[cfg(all(feature = "redb", feature = "blob"))]
fn replay_quarantine(
    tenant: &str,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    batch_digest: Digest256,
    batch_id: &str,
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
) -> Result<Option<QuarantineReceipt>, String> {
    let node_id = quarantine_node_id(
        tenant,
        batch.connector.as_str(),
        batch.provider_checkpoint.stream.as_str(),
        batch_id,
    )?;
    let Some(properties) =
        envelope
            .mutation
            .operations
            .iter()
            .find_map(|operation| match &operation.method {
                Method::AddNode {
                    node_id: id,
                    properties_msgpack,
                } if *id == node_id => Some(properties_msgpack),
                _ => None,
            })
    else {
        return Ok(None);
    };
    let stored: serde_json::Value = rmp_serde::from_slice(properties)
        .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: {error}"))?;
    Ok(Some(QuarantineReceipt {
        reason: replay_receipt_value::<QuarantineReason>(&stored, "reason")?,
        rule_id: replay_receipt_text(&stored, "rule_id")?.to_string(),
        source_digest: batch_digest,
        mapping_revision: replay_receipt_text(&stored, "mapping_revision")?.to_string(),
        restricted_evidence_ref: format!("quarantine:{node_id}"),
        replay: replay_receipt_value::<ReplayDisposition>(&stored, "replay")?,
        prior_accepted_checkpoint: replay_receipt_value::<Option<SourceCheckpoint>>(
            &stored,
            "prior_accepted_checkpoint",
        )?,
        committed_graph_version: replay_graph_version(envelope)?,
    }))
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn prepared_replay(
    ctx: PrepareContext<'_>,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    batch_digest: Digest256,
    mut envelope: medulla_protocol_types::change_envelope::ChangeEnvelope,
) -> Result<PreparedSourceIngestion, String> {
    validate_replay_authority(&ctx, batch_digest, &envelope)?;
    // The stored envelope carries the first attempt's nonce, which the ledger
    // has consumed; this request is a new attempt of the same operation
    // (MEDULLA-INGEST-WORKER-R910.6).
    envelope.mutation.envelope.rebind_attempt(
        ctx.verified
            .attempt_nonce()
            .unwrap_or_else(medulla_types_contract::contract::Nonce::minted),
    )?;
    let batch_id = format!("source-ingest:{}", batch_digest.to_hex());
    if let Some(receipt) =
        replay_quarantine(ctx.tenant_scope, batch, batch_digest, &batch_id, &envelope)?
    {
        return Ok(PreparedSourceIngestion::quarantined(
            envelope,
            batch,
            batch_digest,
            receipt,
        ));
    }
    let receipt = replay_receipt(&envelope, &batch_id)?;
    validate_replay_metadata(batch, &receipt)?;
    let mappings = replay_receipt_value::<Vec<SourceMappingReceipt>>(&receipt, "mappings")?;
    let withdrawals = replay_receipt_value::<Vec<SourceWithdrawal>>(&receipt, "withdrawals")?;
    let tombstones = tombstone_receipts(&ctx, batch, &withdrawals)?;
    let relationship_tombstones = replay_receipt_value::<Vec<SourceRelationshipTombstoneReceipt>>(
        &receipt,
        "relationship_tombstones",
    )?;
    let live_set_digest = receipt
        .get("live_set_digest")
        .filter(|value| !value.is_null())
        .map(|value| {
            serde_json::from_value::<Digest256>(value.clone())
                .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: {error}"))
        })
        .transpose()?;
    let relationship_live_set_digest = receipt
        .get("relationship_live_set_digest")
        .filter(|value| !value.is_null())
        .map(|value| {
            serde_json::from_value::<Digest256>(value.clone())
                .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: {error}"))
        })
        .transpose()?;
    let raw_admissions =
        replay_receipt_value::<Vec<RawAdmissionReceipt>>(&receipt, "raw_admissions")?;
    let relationship_raw_admissions = replay_receipt_value::<Vec<RawRelationshipAdmissionReceipt>>(
        &receipt,
        "relationship_raw_admissions",
    )?;
    let committed_graph_version = replay_graph_version(&envelope)?;
    Ok(PreparedSourceIngestion {
        entailment_focus: Vec::new(),
        new_chunks: Vec::new(),
        class_reports: BTreeMap::new(),
        envelope,
        batch_digest,
        mode: batch.mode,
        mappings,
        raw_admissions,
        relationship_raw_admissions,
        tombstones,
        relationship_tombstones,
        accepted_checkpoint: batch.provider_checkpoint.clone(),
        live_set_digest,
        relationship_live_set_digest,
        affected_count: replay_receipt_u64(&receipt, "affected_count")?,
        relationship_count: replay_receipt_u64(&receipt, "relationship_count")?,
        tombstoned_count: replay_receipt_u64(&receipt, "tombstoned_count")?,
        relationship_tombstoned_count: replay_receipt_u64(
            &receipt,
            "relationship_tombstoned_count",
        )?,
        governance: replay_governance(&receipt)?,
        row_versions: receipt
            .get("row_versions")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: row_versions: {error}"))?
            .unwrap_or_default(),
        documents: receipt
            .get("documents")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: documents: {error}"))?
            .unwrap_or_default(),
        visual: receipt
            .get("visual")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: visual: {error}"))?
            .unwrap_or_default(),
        papers: receipt
            .get("papers")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: papers: {error}"))?
            .unwrap_or_default(),
        facts: receipt
            .get("facts")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: facts: {error}"))?
            .unwrap_or_default(),
        access: receipt
            .get("access")
            .filter(|value| !value.is_null())
            .map(|value| {
                serde_json::from_value(value.clone())
                    .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: access: {error}"))
            })
            .transpose()?,
        containers: receipt
            .get("containers")
            .filter(|value| !value.is_null())
            .map(|value| {
                serde_json::from_value(value.clone()).map_err(|error| {
                    format!("SOURCE_INGESTION_REPLAY_INVALID: containers: {error}")
                })
            })
            .transpose()?,
        reconcile: receipt
            .get("reconcile")
            .filter(|value| !value.is_null())
            .map(|value| {
                serde_json::from_value(value.clone())
                    .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: reconcile: {error}"))
            })
            .transpose()?,
        transcript: receipt
            .get("transcript")
            .filter(|value| !value.is_null())
            .map(|value| {
                serde_json::from_value(value.clone()).map_err(|error| {
                    format!("SOURCE_INGESTION_REPLAY_INVALID: transcript: {error}")
                })
            })
            .transpose()?,
        committed_graph_version,
        drift: Vec::new(),
        quarantine: None,
        embedding_set: medulla_h_ingest_repository::ingestion_admission::EmbeddingSet {
            entries: replay_optional_receipt_value(&receipt, "embedding_set")?,
            exclusions: replay_optional_receipt_value(&receipt, "column_exclusions")?,
        },
    })
}
/// A receipt member older receipts do not carry replays as empty.
#[cfg(all(feature = "redb", feature = "blob"))]
fn replay_optional_receipt_value<T: serde::de::DeserializeOwned>(
    receipt: &serde_json::Value,
    key: &str,
) -> Result<Vec<T>, String> {
    receipt
        .get(key)
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: {key}: {error}"))
}
/// Receipts committed before governance counting carry no `governance` member.
#[cfg(all(feature = "redb", feature = "blob"))]
fn replay_governance(
    receipt: &serde_json::Value,
) -> Result<medulla_ingestion_types::source_governance::GovernanceReport, String> {
    receipt
        .get("governance")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: governance: {error}"))
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_replay_authority(
    ctx: &PrepareContext<'_>,
    batch_digest: Digest256,
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
) -> Result<(), String> {
    let graph_name = envelope
        .mutation
        .identity
        .scope()
        .graph_name()
        .map(|name| name.as_str());
    if envelope.content_version.digest != batch_digest.to_hex()
        || envelope.mutation.identity.tenant().as_str() != ctx.tenant_scope
        || graph_name != Some(ctx.graph_name)
    {
        return Err(
            "SOURCE_INGESTION_REPLAY_CONFLICT: stored envelope authority or digest differs".into(),
        );
    }
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn replay_receipt(
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
    batch_id: &str,
) -> Result<serde_json::Value, String> {
    let properties = envelope
        .mutation
        .operations
        .iter()
        .find_map(|operation| match &operation.method {
            Method::AddNode {
                node_id,
                properties_msgpack,
            } if node_id == batch_id => Some(properties_msgpack),
            _ => None,
        })
        .ok_or_else(|| "SOURCE_INGESTION_REPLAY_INVALID: receipt node is missing".to_string())?;
    rmp_serde::from_slice(properties)
        .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: {error}"))
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_replay_metadata(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    receipt: &serde_json::Value,
) -> Result<(), String> {
    let checkpoint_digest = batch.provider_checkpoint.digest()?;
    if replay_receipt_text(receipt, "checkpoint_digest")? != checkpoint_digest.to_hex() {
        return Err("SOURCE_INGESTION_REPLAY_CONFLICT: checkpoint differs".into());
    }
    let stored_mode = replay_receipt_value::<SourceIngestionMode>(receipt, "mode")?;
    if stored_mode != batch.mode {
        return Err("SOURCE_INGESTION_REPLAY_CONFLICT: ingestion mode differs".into());
    }
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn replay_receipt_value<T: serde::de::DeserializeOwned>(
    receipt: &serde_json::Value,
    field: &str,
) -> Result<T, String> {
    serde_json::from_value(
        receipt
            .get(field)
            .cloned()
            .ok_or_else(|| format!("SOURCE_INGESTION_REPLAY_INVALID: {field} is missing"))?,
    )
    .map_err(|error| format!("SOURCE_INGESTION_REPLAY_INVALID: {field}: {error}"))
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn replay_graph_version(
    envelope: &medulla_protocol_types::change_envelope::ChangeEnvelope,
) -> Result<u64, String> {
    match envelope.mutation.version_expectation {
        medulla_protocol_types::mutation_batch::VersionExpectation::Graph(version) => version
            .checked_add(1)
            .ok_or_else(|| "source ingestion graph version overflow".to_string()),
        _ => Err("SOURCE_INGESTION_REPLAY_INVALID: graph version expectation is missing".into()),
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn replay_receipt_text<'a>(receipt: &'a serde_json::Value, field: &str) -> Result<&'a str, String> {
    receipt
        .get(field)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("SOURCE_INGESTION_REPLAY_INVALID: {field} is missing"))
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn replay_receipt_u64(receipt: &serde_json::Value, field: &str) -> Result<u64, String> {
    receipt
        .get(field)
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| format!("SOURCE_INGESTION_REPLAY_INVALID: {field} is missing"))
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn mapping_digest(
    mapping: &medulla_catalog_types::connector_pack::ConnectorSchemaMapping,
) -> Result<Digest256, String> {
    let bytes = rmp_serde::to_vec_named(mapping)
        .map_err(|error| format!("connector schema mapping encoding failed: {error}"))?;
    Digest256::framed(b"eg/connector-schema-mapping/v1", &[&bytes])
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn relationship_mapping_digest(
    mapping: &medulla_catalog_types::connector_pack::ConnectorRelationshipMapping,
) -> Result<Digest256, String> {
    let bytes = rmp_serde::to_vec_named(mapping)
        .map_err(|error| format!("connector relationship encoding failed: {error}"))?;
    Digest256::framed(b"eg/connector-relationship-mapping/v1", &[&bytes])
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn mapped_properties(
    record: &medulla_source_types_machine::source_ingestion::SourceRecord,
    ontology_class: &str,
    fields: &BTreeMap<String, String>,
    datatypes: &BTreeMap<String, String>,
    mapping_reference: &str,
    raw_digest: &str,
    strict_schema: bool,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    if ontology_class.is_empty() {
        return Err("CONNECTOR_SCHEMA_MAPPING_INVALID: ontology_class is empty".into());
    }
    // A proposed class (`proposal:<id>#<name>`) is stored under its own class name.
    let ontology_class = proposals::proposal_class(ontology_class)
        .map(|(_, class_name)| class_name)
        .unwrap_or(ontology_class);
    let payload = record.payload.value()?;
    let source = payload
        .as_object()
        .ok_or_else(|| "source record payload must be an object".to_string())?;
    let mut mapped = serde_json::Map::new();
    mapped.insert("type".into(), normalize_label(ontology_class).into());
    let mut targets: BTreeSet<String> = [
        "type",
        SOURCE_RECORD_ID,
        "source_stream",
        SOURCE_MAPPING_REFERENCE,
        "source_raw_sha256",
        "source_provenance",
        SOURCE_UPDATED_AT,
        "source_datatypes",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    validate_strict_source_fields(source, fields, strict_schema)?;
    validate_mapping_selector(source, mapping_reference)?;
    map_configured_fields(source, fields, &mut targets, &mut mapped)?;
    insert_datatypes(source, fields, datatypes, &mut mapped)?;
    map_external_tool_id(source, &mut mapped);
    if ontology_class.trim_start_matches(':') == "TranscriptSegment" {
        mapped.extend(
            medulla_source_types_machine::source_transcript::segment_clock_properties(
                source,
                &record.provenance,
            ),
        );
    }
    if ontology_class.trim_start_matches(':')
        == medulla_types::finance_forecast::FORECAST_SAMPLE_CLASS
    {
        // MEDULLA-FINANCE-PRIMITIVES-R902: a forecast is validated and stored from the
        // typed sample, always with `probabilistic = true`; the mapped payload cannot
        // override the flag or the controls.
        let sample = medulla_types::finance_forecast::ForecastSample::from_source(source)?;
        for (name, value) in sample.stored_properties() {
            mapped.insert(name.into(), value);
        }
    }
    insert_source_metadata(&mut mapped, record, mapping_reference, raw_digest)?;
    Ok(mapped)
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn insert_datatypes(
    source: &serde_json::Map<String, serde_json::Value>,
    fields: &BTreeMap<String, String>,
    datatypes: &BTreeMap<String, String>,
    mapped: &mut serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    let mut output = serde_json::Map::new();
    for (field, datatype) in datatypes {
        let target = fields
            .get(field)
            .filter(|target| !target.starts_with("xsd:"))
            .ok_or_else(|| {
                "CONNECTOR_SCHEMA_MAPPING_INVALID: datatype requires a mapped target".to_string()
            })?;
        validate_persisted_datatype(source.get(field), datatype, field)?;
        if source.get(field).is_some_and(|value| !value.is_null()) {
            output.insert(target.clone(), datatype.clone().into());
        }
    }
    if !output.is_empty() {
        mapped.insert("source_datatypes".into(), output.into());
    }
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_persisted_datatype(
    value: Option<&serde_json::Value>,
    datatype: &str,
    field: &str,
) -> Result<(), String> {
    validate_xsd_value(value, datatype, field)?;
    let Some(text) = value.and_then(serde_json::Value::as_str) else {
        return Ok(());
    };
    let valid = match datatype {
        "xsd:date" => jiff::civil::Date::strptime("%Y-%m-%d", text).is_ok(),
        "xsd:dateTime" => text.parse::<jiff::Timestamp>().is_ok(),
        _ => true,
    };
    if valid {
        Ok(())
    } else {
        Err(format!(
            "SOURCE_SCHEMA_TYPE_MISMATCH: {field} does not satisfy {datatype}"
        ))
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn map_configured_fields(
    source: &serde_json::Map<String, serde_json::Value>,
    fields: &BTreeMap<String, String>,
    targets: &mut BTreeSet<String>,
    mapped: &mut serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    for (source_field, target_field) in fields {
        map_configured_field(source, source_field, target_field, targets, mapped)?;
    }
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn map_configured_field(
    source: &serde_json::Map<String, serde_json::Value>,
    source_field: &str,
    target_field: &str,
    targets: &mut BTreeSet<String>,
    mapped: &mut serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    let output_field = mapped_output_field(source, source_field, target_field)?;
    validate_mapping_target(source_field, target_field, &output_field, targets)?;
    if let Some(value) = source.get(source_field) {
        mapped.insert(output_field, value.clone());
    }
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_mapping_target(
    source_field: &str,
    target_field: &str,
    output_field: &str,
    targets: &mut BTreeSet<String>,
) -> Result<(), String> {
    if source_field.is_empty() || target_field.is_empty() || !targets.insert(output_field.into()) {
        return Err(
            "CONNECTOR_SCHEMA_MAPPING_INVALID: field targets must be nonempty and unique".into(),
        );
    }
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn map_external_tool_id(
    source: &serde_json::Map<String, serde_json::Value>,
    mapped: &mut serde_json::Map<String, serde_json::Value>,
) {
    if let Some(external_id) = source.get("externalToolId") {
        mapped.insert("externalToolId".into(), external_id.clone());
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_strict_source_fields(
    source: &serde_json::Map<String, serde_json::Value>,
    fields: &BTreeMap<String, String>,
    strict_schema: bool,
) -> Result<(), String> {
    if !strict_schema {
        return Ok(());
    }
    let mut allowed: BTreeSet<_> = fields.keys().map(String::as_str).collect();
    allowed.extend([
        "id",
        "node_type",
        "externalToolId",
        governance::GOVERNANCE_MEMBER,
        row_version::ROW_VERSION_MEMBER,
        // The text of a text source is read by `stage_source_toc`
        // (MEDULLA-DECISION-ENGINE-R153.3), never by a field mapping.
        medulla_decision_statistical_types::source_toc::SOURCE_TEXT_FIELD,
    ]);
    match source.keys().find(|key| !allowed.contains(key.as_str())) {
        Some(unknown) => Err(format!(
            "SOURCE_SCHEMA_FIELD_UNKNOWN: strict mapping does not select {unknown}"
        )),
        None => Ok(()),
    }
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn mapped_output_field(
    source: &serde_json::Map<String, serde_json::Value>,
    source_field: &str,
    target_field: &str,
) -> Result<String, String> {
    if !target_field.starts_with("xsd:") {
        return Ok(target_field.to_owned());
    }
    validate_xsd_value(source.get(source_field), target_field, source_field)?;
    Ok(source_field.to_owned())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_mapping_selector(
    source: &serde_json::Map<String, serde_json::Value>,
    mapping_reference: &str,
) -> Result<(), String> {
    let Some(declared) = source.get("node_type").and_then(serde_json::Value::as_str) else {
        return Ok(());
    };
    let selected = mapping_reference
        .rsplit_once("#mappings/")
        .map(|(_, key)| key)
        .ok_or_else(|| "SOURCE_MAPPING_SELECTOR_INVALID: keyed mapping is required".to_string())?;
    if declared != selected {
        return Err("SOURCE_MAPPING_SELECTOR_MISMATCH: node_type and mapping differ".into());
    }
    Ok(())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_xsd_value(
    value: Option<&serde_json::Value>,
    datatype: &str,
    field: &str,
) -> Result<(), String> {
    let Some(value) = value else {
        return match datatype {
            "xsd:string"
            | "xsd:date"
            | "xsd:dateTime"
            | "xsd:anyURI"
            | "xsd:boolean"
            | "xsd:integer"
            | "xsd:int"
            | "xsd:long"
            | "xsd:nonNegativeInteger"
            | "xsd:decimal"
            | "xsd:double"
            | "xsd:float" => Ok(()),
            _ => Err(format!(
                "CONNECTOR_SCHEMA_MAPPING_INVALID: unknown datatype {datatype}"
            )),
        };
    };
    let valid = match datatype {
        "xsd:string" | "xsd:date" | "xsd:dateTime" | "xsd:anyURI" => value.is_string(),
        "xsd:boolean" => value.is_boolean(),
        "xsd:integer" | "xsd:int" | "xsd:long" => {
            value.as_i64().is_some() || value.as_u64().is_some()
        }
        "xsd:nonNegativeInteger" => value.as_u64().is_some(),
        "xsd:decimal" | "xsd:double" | "xsd:float" => value.is_number(),
        _ => {
            return Err(format!(
                "CONNECTOR_SCHEMA_MAPPING_INVALID: unknown datatype {datatype}"
            ));
        }
    };
    if valid {
        Ok(())
    } else {
        Err(format!(
            "SOURCE_SCHEMA_TYPE_MISMATCH: {field} does not satisfy {datatype}"
        ))
    }
}
/// The core provenance predicates every ingested record carries
/// (MEDULLA-INGEST-WORKER-R003.19): the record id, the as-of time and the mapping
/// reference, under the one ontology IRI base.
pub const SOURCE_RECORD_ID: &str = medulla_types::ontology_iri!("core#sourceRecordId");
/// See [`SOURCE_RECORD_ID`].
pub const SOURCE_UPDATED_AT: &str = medulla_types::ontology_iri!("core#sourceUpdatedAt");
/// See [`SOURCE_RECORD_ID`].
pub const SOURCE_MAPPING_REFERENCE: &str =
    medulla_types::ontology_iri!("core#sourceMappingReference");
#[cfg(all(feature = "redb", feature = "blob"))]
fn insert_source_metadata(
    mapped: &mut serde_json::Map<String, serde_json::Value>,
    record: &medulla_source_types_machine::source_ingestion::SourceRecord,
    mapping_reference: &str,
    raw_digest: &str,
) -> Result<(), String> {
    mapped.insert(SOURCE_RECORD_ID.into(), record.record_id.clone().into());
    mapped.insert("source_stream".into(), record.stream.as_str().into());
    mapped.insert(SOURCE_MAPPING_REFERENCE.into(), mapping_reference.into());
    mapped.insert("source_raw_sha256".into(), raw_digest.into());
    mapped.insert(
        "source_provenance".into(),
        serde_json::to_value(&record.provenance)
            .map_err(|error| format!("source provenance encoding failed: {error}"))?,
    );
    if let Some(updated_at) = &record.updated_at {
        mapped.insert(SOURCE_UPDATED_AT.into(), updated_at.clone().into());
    }
    Ok(())
}
/// The node id a source record of this tenant, connector and stream is stored under.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn source_record_node_id(
    tenant: &str,
    connector: &str,
    stream: &str,
    record_id: &str,
) -> Result<String, String> {
    source_node_id(tenant, connector, stream, record_id)
}
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn source_node_id(
    tenant: &str,
    connector: &str,
    stream: &str,
    record_id: &str,
) -> Result<String, String> {
    source_scoped_id(
        "source",
        b"eg/source-record-identity/v1",
        [tenant, connector, stream, record_id],
    )
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn canonical_relationship_id(
    tenant: &str,
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    relationship: &medulla_source_types_machine::source_ingestion::SourceRelationship,
) -> Result<String, String> {
    Ok(format!(
        "source-relation:{}",
        Digest256::framed(
            b"eg/source-relationship-identity/v2",
            &[
                tenant.as_bytes(),
                batch.connector.as_str().as_bytes(),
                batch.provider_checkpoint.stream.as_str().as_bytes(),
                relationship.relation_reference.as_bytes(),
                relationship.source.stream.as_str().as_bytes(),
                relationship.source.record_id.as_bytes(),
                relationship.target.stream.as_str().as_bytes(),
                relationship.target.record_id.as_bytes(),
            ],
        )?
        .to_hex()
    ))
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn source_relationship_marker_id(
    tenant: &str,
    connector: &str,
    stream: &str,
    relationship_id: &str,
) -> Result<String, String> {
    source_scoped_id(
        "source-relationship",
        b"eg/source-relationship-identity/v1",
        [tenant, connector, stream, relationship_id],
    )
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn source_scoped_id(prefix: &str, domain: &[u8], parts: [&str; 4]) -> Result<String, String> {
    let framed = parts.map(str::as_bytes);
    Ok(format!(
        "{prefix}:{}",
        Digest256::framed(domain, &framed)?.to_hex()
    ))
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn short_digest(value: &str) -> Result<String, String> {
    Ok(Digest256::framed(b"eg/source-lineage-id/v1", &[value.as_bytes()])?.to_hex())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn relationship_lineage_digest(value: &str) -> Result<String, String> {
    Ok(Digest256::framed(b"eg/source-relationship-lineage-id/v1", &[value.as_bytes()])?.to_hex())
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn policy(
    object_id: &str,
    tenant: &str,
    subject_set_digest: &str,
    revision: u64,
) -> medulla_protocol_types_result_contract::change_envelope::PolicyRecord {
    policy_with_operation(
        object_id,
        tenant,
        subject_set_digest,
        revision,
        medulla_protocol_types_result_contract::change_envelope::MaterialOperation::Upsert,
    )
}
#[cfg(all(feature = "redb", feature = "blob"))]
fn policy_with_operation(
    object_id: &str,
    tenant: &str,
    subject_set_digest: &str,
    revision: u64,
    operation: medulla_protocol_types_result_contract::change_envelope::MaterialOperation,
) -> medulla_protocol_types_result_contract::change_envelope::PolicyRecord {
    medulla_protocol_types_result_contract::change_envelope::PolicyRecord {
        policy_id: format!("policy:{}", object_id),
        operation,
        object_id: object_id.into(),
        tenant: tenant.into(),
        classification: "tenant-private".into(),
        policy_version: format!("connector-pack-revision-{revision}"),
        subject_set_digest: subject_set_digest.into(),
        retention_policy: "source-ingestion".into(),
        legal_hold: false,
    }
}
#[cfg(all(test, feature = "redb", feature = "blob"))]
mod tests {
    use super::*;
    use medulla_catalog_types::connector_pack::McpCatalogSnapshotBinding;
    #[cfg(all(feature = "redb", feature = "blob"))]
    use medulla_source_types_machine::source_ingestion::SourceIngestionBatch;
    use medulla_source_types_machine::{
        source_ingestion::SourceJson, source_ingestion::SourceRecord,
        source_ingestion::SourceRecordProvenance,
    };
    use medulla_types_contract::contract::ResourceId;

    fn record() -> SourceRecord {
        SourceRecord {
            stream: ResourceId::new("items").unwrap(),
            record_id: "item-1".into(),
            mapping_reference: "connector:demo#mappings/item".into(),
            payload: SourceJson::new(serde_json::json!({"id": 7, "name": "seven"})).unwrap(),
            updated_at: None,
            provenance: SourceRecordProvenance {
                connector: ResourceId::new("demo").unwrap(),
                adapter_kind: ResourceId::new("mcp").unwrap(),
                server: "server".into(),
                tool: "list_items".into(),
                tool_schema_sha256: Digest256::from_bytes([3; 32]),
                source_uri: "demo:items:item-1".into(),
            },
            column_profiles: Default::default(),
        }
    }

    // spec: MEDULLA-INGEST-WORKER-R606.2
    #[test]
    fn stamps_and_label_normalization() {
        assert_eq!(normalize_label("Document"), "Document");
        assert_eq!(normalize_label(":Document"), "Document");
        assert_eq!(
            normalize_label("https://knuckles-team.github.io/ontology/core#Doc-Type"),
            "Doc_Type"
        );
        // NFC: `e` + combining acute composes to one char, which is then outside the alphabet.
        assert_eq!(normalize_label("Cafe\u{301}"), "Caf_");
        let mut properties = mapped_properties(
            &record(),
            "Document",
            &BTreeMap::new(),
            &BTreeMap::new(),
            "connector:demo#mappings/item",
            &"a".repeat(64),
            false,
        )
        .unwrap();
        stamp_record(
            &mut properties,
            &medulla_types::ingest_materialize::MaterializeStamp {
                source_system: "demo".into(),
                source_id: "item-1".into(),
                ingest_time_ms: 42,
            },
        );
        assert_eq!(properties.get("source_system").unwrap(), "demo");
        assert_eq!(properties.get("source_id").unwrap(), "item-1");
        assert_eq!(properties.get("ingest_time_ms").unwrap(), 42);
        assert_eq!(properties.get("type").unwrap(), "Document");
    }

    #[test]
    fn mapping_is_manifest_owned_and_drops_unmapped_source_fields() {
        let mapping = BTreeMap::from([("name".to_string(), "label".to_string())]);
        let properties = mapped_properties(
            &record(),
            "Document",
            &mapping,
            &BTreeMap::new(),
            "connector:demo#mappings/item",
            &"a".repeat(64),
            false,
        )
        .unwrap();
        assert_eq!(properties.get("type").unwrap(), "Document");
        assert_eq!(properties.get("label").unwrap(), "seven");
        assert!(!properties.contains_key("id"));
    }

    #[test]
    fn mapping_accepts_optional_fields_and_refuses_reserved_targets() {
        let missing = BTreeMap::from([("absent".to_string(), "label".to_string())]);
        assert!(mapped_properties(
            &record(),
            "Document",
            &missing,
            &BTreeMap::new(),
            "connector:demo#mappings/item",
            &"a".repeat(64),
            false,
        )
        .is_ok());

        let reserved = BTreeMap::from([("name".to_string(), "source_raw_sha256".to_string())]);
        assert!(mapped_properties(
            &record(),
            "Document",
            &reserved,
            &BTreeMap::new(),
            "connector:demo#mappings/item",
            &"a".repeat(64),
            false,
        )
        .unwrap_err()
        .contains("targets"));
    }

    #[test]
    fn strict_schema_and_datatype_mapping_fail_closed() {
        let xsd = BTreeMap::from([("id".to_string(), "xsd:string".to_string())]);
        assert!(mapped_properties(
            &record(),
            "Document",
            &xsd,
            &BTreeMap::new(),
            "connector:demo#mappings/item",
            &"a".repeat(64),
            false,
        )
        .unwrap_err()
        .contains("SOURCE_SCHEMA_TYPE_MISMATCH"));

        let strict = BTreeMap::from([("name".to_string(), "xsd:string".to_string())]);
        assert!(mapped_properties(
            &record(),
            "Document",
            &strict,
            &BTreeMap::new(),
            "connector:demo#mappings/item",
            &"a".repeat(64),
            true,
        )
        .is_ok());
        let mut extra = record();
        extra.payload =
            SourceJson::new(serde_json::json!({"id": 7, "name": "seven", "extra": 1})).unwrap();
        assert!(mapped_properties(
            &extra,
            "Document",
            &strict,
            &BTreeMap::new(),
            "connector:demo#mappings/item",
            &"a".repeat(64),
            true,
        )
        .unwrap_err()
        .contains("SOURCE_SCHEMA_FIELD_UNKNOWN"));
    }

    #[test]
    fn declared_node_type_must_match_the_exact_mapping_selector() {
        let mut selected = record();
        selected.payload = SourceJson::new(serde_json::json!({
            "node_type": "other",
            "name": "seven"
        }))
        .unwrap();
        assert!(mapped_properties(
            &selected,
            "Document",
            &BTreeMap::from([("name".to_string(), "xsd:string".to_string())]),
            &BTreeMap::new(),
            "connector:demo#mappings/item",
            &"a".repeat(64),
            true,
        )
        .unwrap_err()
        .contains("SOURCE_MAPPING_SELECTOR_MISMATCH"));
    }

    #[test]
    fn mapping_persists_explicit_datetime_type_and_refuses_invalid_values() {
        let fields = BTreeMap::from([("name".to_string(), "observationTime".to_string())]);
        let datatypes = BTreeMap::from([("name".to_string(), "xsd:dateTime".to_string())]);
        let mut row = record();
        row.payload = SourceJson::new(serde_json::json!({"name":"2025-01-01T12:00:00Z"})).unwrap();
        let properties = mapped_properties(
            &row,
            "WeatherObservation",
            &fields,
            &datatypes,
            "connector:demo#mappings/item",
            &"a".repeat(64),
            false,
        )
        .unwrap();
        assert_eq!(properties["observationTime"], "2025-01-01T12:00:00Z");
        assert_eq!(
            properties["source_datatypes"]["observationTime"],
            "xsd:dateTime"
        );
        row.payload = SourceJson::new(serde_json::json!({"name":"not-a-date"})).unwrap();
        let error = mapped_properties(
            &row,
            "WeatherObservation",
            &fields,
            &datatypes,
            "connector:demo#mappings/item",
            &"a".repeat(64),
            false,
        )
        .unwrap_err();
        assert!(error.contains("SOURCE_SCHEMA_TYPE_MISMATCH"), "{error}");
        assert!(mapped_properties(
            &row,
            "WeatherObservation",
            &fields,
            &BTreeMap::from([("missing".into(), "xsd:dateTime".into())]),
            "connector:demo#mappings/item",
            &"a".repeat(64),
            false
        )
        .is_err());
    }

    /// Hydration can carry more than one ontology relation over the same
    /// endpoints. The source projection must retain each relation in the edge
    /// identity field so callers can read either relation independently.
    #[test]
    fn hydration_projects_parallel_relations_as_independent_typed_edges() {
        use medulla_catalog_types::{
            connector_pack::ConnectorRelationshipMapping, connector_pack::ConnectorSchemaMapping,
        };
        use medulla_source_types_machine::{
            source_ingestion::SourceEntityRef, source_ingestion::SourceIngestionRequest,
            source_ingestion::SourceRelationship,
        };

        struct NoReadPersistence;
        impl medulla_server_api::api::persistence::PersistenceBackend for NoReadPersistence {
            fn shutdown(&self) {}
        }

        let core = medulla_graph_core::graph::GraphCore::new();
        let source_node =
            source_node_id("tenant-shared", "demo-connector", "items", "source").unwrap();
        let target_node =
            source_node_id("tenant-shared", "demo-connector", "items", "target").unwrap();
        core.add_node(
            source_node.clone(),
            rmp_serde::to_vec_named(&serde_json::json!({"type":"Document"})).unwrap(),
        );
        core.add_node(
            target_node.clone(),
            rmp_serde::to_vec_named(&serde_json::json!({"type":"Document"})).unwrap(),
        );
        let mut batch = medulla_source_types_machine::source_ingestion::fixtures::request()
            .as_batch()
            .clone();
        batch.expected_previous_checkpoint = None;
        let mut records = batch.records.as_slice().to_vec();
        records[0].record_id = "source".into();
        let mut target_record = records[0].clone();
        target_record.record_id = "target".into();
        records.push(target_record);
        batch.records = medulla_types_contract::contract::BoundedVec::new(records).unwrap();
        let relation_types = [
            "declares",
            "calls",
            "inherits",
            "realizes",
            "depends_on",
            "definedBy",
            "testedBy",
            "specifiedBy",
            "releasedIn",
        ];
        let source = SourceEntityRef {
            stream: ResourceId::new("items").unwrap(),
            record_id: "source".into(),
        };
        let target = SourceEntityRef {
            stream: ResourceId::new("items").unwrap(),
            record_id: "target".into(),
        };
        let provenance = batch.records.as_slice()[0].provenance.clone();
        let relationships: Vec<_> = relation_types
            .iter()
            .map(|relation_type| SourceRelationship {
                source: source.clone(),
                target: target.clone(),
                relation_reference: format!(
                    "connector:demo-connector#relations/Document/{relation_type}"
                ),
                properties: None,
                provenance: provenance.clone(),
            })
            .collect();
        batch.relationships =
            medulla_source_types_machine::source_ingestion::SourceRelationships::new(relationships)
                .unwrap();
        let request = SourceIngestionRequest::new(batch).unwrap();
        let batch = request.as_batch();
        let catalog = McpCatalogSnapshotBinding {
            configuration_revision: 1,
            catalog_generation: 1,
            snapshot_digest: Digest256::from_bytes([4; 32]),
            child_connection_generation: 1,
            authorization_scope_digest: Digest256::from_bytes([5; 32]),
        };

        let mut resolved = ResolvedIngestionMappings {
            entities: BTreeMap::from([(
                "connector:demo-connector#mappings/item".into(),
                medulla_persistence_catalog_ledgers::connector_pack::ResolvedConnectorSchemaMapping {
                    mapping_reference: "connector:demo-connector#mappings/item".into(),
                    schema_mapping: ConnectorSchemaMapping {
                        ontology_class: "Document".into(),
                        fields: BTreeMap::new(),
                        datatypes: BTreeMap::new(),
                        entity_iri_prefix: None,
                    },
                    body_sha256: Digest256::from_bytes([8; 32]),
                    entry_revision: 1,
                    content_digest: Digest256::from_bytes([9; 32]),
                    catalog: catalog.clone(),
                },
            )]),
            relationships: BTreeMap::new(),
            receipts: Vec::new(),
            entry_revision: Some(1),
        };
        for relation_type in relation_types {
            let relation_mapping =
                medulla_persistence_catalog_ledgers::connector_pack::ResolvedConnectorRelationshipMapping {
                    relation_reference: format!(
                        "connector:demo-connector#relations/Document/{relation_type}"
                    ),
                    relation: ConnectorRelationshipMapping {
                        source_resource: "Document".into(),
                        relationship: relation_type.into(),
                        target_resource: "Document".into(),
                        lpg_rel_type: relation_type.into(),
                    },
                    body_sha256: Digest256::from_bytes([6; 32]),
                    entry_revision: 1,
                    content_digest: Digest256::from_bytes([7; 32]),
                    catalog: catalog.clone(),
                };
            resolved.relationships.insert(
                relation_mapping.relation_reference.clone(),
                relation_mapping,
            );
        }

        let verified =
            medulla_server_api_knob_config::authority_context::VerifiedRequestContext::verified_for_test_with_scopes(
                "source-ingest-r0092",
                "tenant-shared",
                &["source:ingest", "blob:write", "kg:read", "kg:write"],
            );
        let authority =
            medulla_server_api_knob_config::carrier::CarrierAuthority::from_verified(&verified)
                .unwrap();
        let state = Arc::new(RwLock::new(
            medulla_server_api::state::ServerState::new_for_test(
                "source-ingest-r0092",
                medulla_server_api::state::ServerState::test_isolation("source-ingest-r0092"),
            ),
        ));
        let context = PrepareContext {
            state: &state,
            request_id: 17,
            graph_name: "r0092",
            tenant_scope: "tenant-shared",
            verified: &verified,
            graph_version: 0,
            placement_epoch: 0,
            fencing_token: None,
            schema_sources: Arc::new(medulla_graph_schema_sources::GraphSchemaSources::default()),
            core: Arc::new(medulla_graph_core::graph::GraphCore::new()),
            subclass_closure: None,
        };
        let blob_dir = tempfile::tempdir().unwrap();
        let blob =
            medulla_server_ops::api::ingest::cursors_for_test(blob_dir.path().to_str().unwrap());
        let persistence = NoReadPersistence;
        let mut admitted = AdmittedRecords {
            raw_admissions: Vec::new(),
            relationship_raw_admissions: Vec::new(),
            blobs: BTreeMap::new(),
            record_blobs: BTreeMap::new(),
            methods: Vec::new(),
            lineage: Vec::new(),
            policies: Vec::new(),
            tombstone_count: 0,
            governance: Default::default(),
            row_versions: Default::default(),
            papers: Default::default(),
            class_reports: BTreeMap::new(),
        };
        admit_relationships(
            RelationshipAdmissionContext {
                ctx: &context,
                batch,
                authority: &authority,
                blob: &blob,
                resolved: &resolved,
                policy_subject: "agent:source-ingest-r0092",
                persistence: &persistence,
                graph_fname: "r0092",
            },
            &mut admitted,
        )
        .unwrap();
        for method in admitted.methods {
            if let Method::AddEdge {
                source_id,
                target_id,
                properties_msgpack,
            } = method
            {
                core.add_edge(source_id, target_id, properties_msgpack)
                    .unwrap();
            }
        }

        let edges = core.typed_edges_between(&source_node, &target_node);
        let relation_types: Vec<_> = edges.iter().map(|(kind, _)| kind.as_str()).collect();
        let expected = [
            "declares",
            "calls",
            "inherits",
            "realizes",
            "depends_on",
            "definedBy",
            "testedBy",
            "specifiedBy",
            "releasedIn",
        ];
        assert_eq!(relation_types, expected);
        for expected in expected {
            let (_, properties) = edges
                .iter()
                .find(|(kind, _)| kind == expected)
                .expect("each relation must be independently readable");
            let decoded = medulla_types::msgpack::decode_property_value(properties).unwrap();
            assert_eq!(decoded["relationship"], expected);
        }
    }
    /// A stub durable store that holds the one stream content version.
    #[cfg(all(feature = "redb", feature = "blob"))]
    struct StreamVersionStore {
        stored: std::sync::Mutex<
            Option<medulla_protocol_types_result_contract::change_envelope::ContentVersion>,
        >,
    }

    #[cfg(all(feature = "redb", feature = "blob"))]
    #[async_trait::async_trait]
    impl medulla_server_api::api::persistence::PersistenceBackend for StreamVersionStore {
        async fn read_content_version(
            &self,
            _graph_fname: &str,
            _tenant: &str,
            object_id: &str,
        ) -> Result<
            Option<medulla_protocol_types_result_contract::change_envelope::ContentVersion>,
            String,
        > {
            Ok(self
                .stored
                .lock()
                .unwrap()
                .clone()
                .filter(|version| version.object_id == object_id))
        }

        fn shutdown(&self) {}
    }

    #[cfg(all(feature = "redb", feature = "blob"))]
    fn stream_batch(page: u64, server: &str) -> SourceIngestionBatch {
        let mut batch = medulla_source_types_machine::source_ingestion::fixtures::request()
            .as_batch()
            .clone();
        batch.provider_checkpoint.position =
            SourceJson::new(serde_json::json!({"page": page})).unwrap();
        let mut records = batch.records.as_slice().to_vec();
        records[0].payload = SourceJson::new(serde_json::json!({"id": page})).unwrap();
        records[0].provenance.server = server.into();
        batch.records = medulla_types_contract::contract::BoundedVec::new(records).unwrap();
        batch
    }

    #[cfg(all(feature = "redb", feature = "blob"))]
    fn stream_envelope(
        batch: &SourceIngestionBatch,
        previous: Option<String>,
    ) -> (
        Digest256,
        medulla_protocol_types::change_envelope::ChangeEnvelope,
    ) {
        let batch_digest = SourceIngestionRequest::new(batch.clone())
            .unwrap()
            .batch_digest()
            .unwrap();
        let batch_id = format!("source-ingest:{}", batch_digest.to_hex());
        let verified = VerifiedRequestContext::verified_for_test_in_tenant("agent:ingest", "t");
        let mutation = medulla_server_api::batch_compile::GraphWriteScope {
            request_id: 1,
            graph_name: "g",
            tenant_scope: "t",
            verified: &verified,
            graph_version: 0,
            placement_epoch: 0,
            fencing_token: None,
        }
        .compile(
            &batch_id,
            vec![Method::AddNode {
                node_id: "n".into(),
                properties_msgpack: vec![0x80],
            }],
        )
        .unwrap();
        let stream_object_id = source_marker_id("t", batch).unwrap();
        // The content-version object is material, so the envelope carries its
        // governance proof exactly as `prepare` attaches it for the marker.
        let marker_policy = policy(&stream_object_id, "t", &policy_subject("t").unwrap(), 1);
        let envelope = build_envelope(
            batch,
            &batch_id,
            EnvelopeContents {
                batch_digest,
                mutation,
                blobs: BTreeMap::new(),
                policies: vec![marker_policy],
                lineage: Vec::new(),
                mapping_revision: 1,
                stream_object_id,
                previous_stream_digest: previous,
            },
        )
        .unwrap();
        (batch_digest, envelope)
    }

    // spec: MEDULLA-INGEST-WORKER-R910.1
    #[cfg(all(feature = "redb", feature = "blob"))]
    #[test]
    fn stream_object_id_ignores_batch_and_source_name() {
        let first = stream_batch(2, "server-a");
        let second = stream_batch(3, "server-b");
        let (first_digest, first_envelope) = stream_envelope(&first, None);
        let (second_digest, second_envelope) = stream_envelope(&second, None);
        assert_ne!(first_digest, second_digest, "the batches differ");
        let object_id = &first_envelope.content_version.object_id;
        assert_eq!(object_id, &second_envelope.content_version.object_id);
        assert_eq!(object_id, &source_marker_id("t", &first).unwrap());
        let hex = object_id.strip_prefix("source-live-set:").unwrap();
        assert_eq!(hex.len(), 64);
        assert!(hex.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(!object_id.contains(&first_digest.to_hex()));
        let mut other_stream = first.clone();
        other_stream.provider_checkpoint.stream = ResourceId::new("other").unwrap();
        assert_ne!(object_id, &source_marker_id("t", &other_stream).unwrap());
        assert_ne!(object_id, &source_marker_id("t2", &first).unwrap());
    }

    // spec: MEDULLA-INGEST-WORKER-R910.2
    #[cfg(all(feature = "redb", feature = "blob"))]
    #[tokio::test]
    async fn previous_digest_is_none_then_prior_batch_digest() {
        let store = StreamVersionStore {
            stored: std::sync::Mutex::new(None),
        };
        let first = stream_batch(2, "server");
        let marker = source_marker_id("t", &first).unwrap();
        let (_, probe) = stream_envelope(&first, None);
        let none = stream_content_digest(&store, "g", &probe.mutation, &marker)
            .await
            .unwrap();
        assert_eq!(none, None, "the first batch of a stream chains from none");
        let (first_digest, first_envelope) = stream_envelope(&first, none);
        assert_eq!(first_envelope.content_version.previous_digest, None);
        *store.stored.lock().unwrap() = Some(first_envelope.content_version.clone());

        let prior = stream_content_digest(&store, "g", &probe.mutation, &marker)
            .await
            .unwrap();
        assert_eq!(prior.as_deref(), Some(first_digest.to_hex().as_str()));
        let second = stream_batch(3, "server");
        let (_, second_envelope) = stream_envelope(&second, prior);
        assert_eq!(
            second_envelope.content_version.previous_digest.as_deref(),
            Some(first_digest.to_hex().as_str())
        );
        // A resubmitted batch has the same digest and the same envelope id.
        let (again_digest, again) = stream_envelope(&first, None);
        assert_eq!(again_digest, first_digest);
        assert_eq!(again.envelope_id, first_envelope.envelope_id);
    }
}
#[cfg(all(test, feature = "redb", feature = "blob"))]
mod admit_kind_tests {
    use super::admit_kind;
    use medulla_source_types_machine::source_ingestion::batch_kind::SourceBatchKind;

    // spec: MEDULLA-REPO-INGEST-R002.1.6
    #[test]
    fn skill_documents_and_facts_are_admitted() {
        assert!(admit_kind(SourceBatchKind::SkillDocuments).is_ok());
        // MEDULLA-INGEST-WORKER-R701.3 admits `facts` through `facts::admit_facts`, so the
        // refusal of the kind that R002.1.6 named no longer applies.
        assert!(admit_kind(SourceBatchKind::Facts).is_ok());
    }
}
