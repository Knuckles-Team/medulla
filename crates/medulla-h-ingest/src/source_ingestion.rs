//! RF-ADR-009 native raw-source ingestion preparation: the served `prepare` entry point.
//!
//! This module owns CaptureRaw -> AdmitRaw -> ValidateBatch -> MapBatch.  The
//! existing ChangeEnvelope commit authority owns the final IngestBatch step, so
//! there is one graph mutation path and one cursor compare-and-swap authority.
//! `prepare` and the record admission that needs the document, paper and
//! media-derivation modules live here; every shared step lives in
//! `medulla_h_ingest_transcript::source_ingestion`.

#[cfg(all(feature = "redb", feature = "blob"))]
use std::collections::{BTreeMap, BTreeSet};
#[cfg(all(feature = "redb", feature = "blob"))]
use std::sync::Arc;

#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_ingestion_types::source_governance::RefusedSourceRecord;
use medulla_source_types_machine::source_ingestion::SourceIngestionRequest;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_source_types_machine::{
    source_document::DocumentIngestError, source_ingestion::RawAdmissionReceipt,
};
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_types_contract::contract::Digest256;

#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_protocol_types::protocol::Method;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_server_api_knob_config::carrier::CarrierAuthority;

#[cfg(all(feature = "redb", feature = "blob"))]
use crate::paper_ingest;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_h_ingest_source::source_ingestion::{
    action_record, bookmark, containers, drift_gate, facts, governance, permissions, row_version,
    skill_document,
};
#[cfg(all(
    feature = "redb",
    feature = "blob",
    feature = "query",
    feature = "modality-serving"
))]
use medulla_h_ingest_transcript::source_ingestion::sweep;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_h_ingest_transcript::source_ingestion::{
    admit_kind, admit_raw, admit_relationship_tombstones, admit_relationships, admit_tombstones,
    admitted_embedding_set, authorize_empty_reconciliation, authorize_ingestion, build_envelope,
    compile_mutation, decode_permission_items, load_persistence, load_resources, mapped_properties,
    normalize_label, permission_clock_ms, permission_receipt_method, policy, policy_subject,
    prepared_replay, quarantine_prepared, raw_blob_reference, read_held_chunk, read_held_claims,
    read_held_concepts, read_held_containers, read_held_pairs, read_held_records,
    read_held_row_versions, receipt_method, reconcile_batch, relationship_tombstone_receipts,
    require_provenance, resolve_mappings, row_version_node_ids, short_digest, source_marker_id,
    source_node_id, source_scoped_id, stage_source_toc, stamp_record, stored_pieces,
    stream_content_digest, tombstone_receipts, AdmissionSinks, AdmittedRecord, AdmittedRecords,
    BlobTarget, EnvelopeContents, PaperLookups, PermissionReports, QuarantineInputs, RawAdmissions,
    ReceiptReports, RelationshipAdmissionContext, ResolvedIngestionMappings, SourceLiveSetMarker,
};
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_h_ingest_transcript::source_ingestion::{media_tag, proposals, quality, transcript};
use medulla_h_ingest_transcript::source_ingestion::{PrepareContext, PreparedSourceIngestion};

#[cfg(all(feature = "redb", feature = "blob"))]
pub mod documents;
#[cfg(all(feature = "redb", feature = "blob"))]
mod media_derivation;
pub mod spec_projection;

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
    let mut candidates = read_lsh_candidates(
        persistence.as_ref(),
        &graph_fname,
        &bucket_ids,
        layout.signature_len(),
    )
    .await?;
    forget_unread_candidates(&ctx, &authority, &mut candidates).await;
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
    // A record the source delivers is not missing: it leaves the plan of the stream's sweep in
    // the commit that stores it (MEDULLA-INGEST-WORKER-R903.7).
    #[cfg(all(feature = "query", feature = "modality-serving"))]
    if !batch.records.is_empty() {
        let plan_id = sweep::plan_node_id(
            ctx.tenant_scope,
            batch.connector.as_str(),
            batch.provider_checkpoint.stream.as_str(),
        )?;
        let plan = persistence
            .read_node(&graph_fname, &plan_id)
            .await?
            .map(|bytes| {
                rmp_serde::from_slice::<sweep::StoredPlan>(&bytes)
                    .map_err(|error| format!("SOURCE_RECONCILE_PLAN_INVALID: {error}"))
            })
            .transpose()?;
        let records = batch.records.iter();
        let delivered = records.map(|r| (r.stream.as_str(), r.record_id.as_str()));
        if let Some(method) = plan
            .map(|plan| sweep::delivered_method(plan, delivered))
            .transpose()?
            .flatten()
        {
            admitted.methods.push(method);
            admitted.policies.push(policy(
                &plan_id,
                ctx.tenant_scope,
                &policy_subject,
                reconciliation.entry_revision,
            ));
        }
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
            refused_records: &admitted.refused_records,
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
        refused_records: admitted.refused_records.clone(),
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
    let mut refused_records: Vec<RefusedSourceRecord> = Vec::new();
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
            refused_records.extend(
                admission
                    .refused
                    .iter()
                    .map(|(record_ref, refusal)| refusal.of_record(stream, record_ref)),
            );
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
            refused_records.extend(
                admission
                    .refused
                    .iter()
                    .map(|(group_id, refusal)| refusal.of_record(stream, group_id)),
            );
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
                        node.get(medulla_types::tenant_identity::NODE_TENANT_PROPERTY)
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|stamp| {
                                medulla_types::tenant_identity::same_tenant(stamp, ctx.tenant_scope)
                            })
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
            let mut decoded = facts::decode_facts(body)?;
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
            let marked = facts::leave_out_marked(&ctx.core, &mut decoded, chunk.as_ref())?;
            let nothing_left = marked > 0 && decoded.batch.facts.is_empty();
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
            let admission = if !nothing_left
                && decoded.batch.admission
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
                let radius = facts::admission_radius(inputs.policy.as_ref());
                let focus = |additions: &[medulla_rdf::oxrdf::Triple]| {
                    facts::focus_reader(&ctx.core, additions, radius)
                };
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
            fact_report.marked_document = marked;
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
    refuse_batch_when_asked(batch, &refused_records)?;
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
            refused_records: &refused_records,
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
        refused_records,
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

/// Drop the documents the sender of the batch does not read from the `candidates`: neither a link
/// nor a refused text may tell it that somebody else holds nearly the same one
/// (MEDULLA-IDENTITY-R944). A sender reads what it brought in itself.
#[cfg(all(feature = "redb", feature = "blob"))]
async fn forget_unread_candidates(
    ctx: &PrepareContext<'_>,
    authority: &CarrierAuthority,
    candidates: &mut documents::LshCandidates,
) {
    use medulla_kernel::kernel::dispatch_support::{with_marked_row_work, MarkedRowWork};
    let isolation = ctx.state.read().await.isolation.clone();
    // A System identity reads every row.
    if isolation.is_system(ctx.verified.agent_id()) || candidates.members.is_empty() {
        return;
    }
    let sender = medulla_server_api_knob_config::caller_rows::RowWriter {
        isolation: &isolation,
        agent: ctx.verified.agent_id(),
        principal: Some(authority.actor_scope()),
        tenant: ctx.tenant_scope,
        scopes: authority.scopes(),
        in_agent_run: authority.acting_run().is_some(),
        reader: authority.reader(),
    };
    with_marked_row_work(MarkedRowWork::SourceSync, async {
        candidates
            .members
            .retain(|id, _| sender.may_be_told_of(&ctx.core, id));
    })
    .await;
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

/// Refuse the whole batch with its first refused record when the caller asked for that
/// (MEDULLA-INGEST-WORKER-R900.7). Called before anything commits.
#[cfg(all(feature = "redb", feature = "blob"))]
fn refuse_batch_when_asked(
    batch: &medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    refused_records: &[RefusedSourceRecord],
) -> Result<(), String> {
    use medulla_source_types_machine::source_ingestion::OnRefusedRecord;
    match (batch.on_refused_record, refused_records.first()) {
        (OnRefusedRecord::RefuseBatch, Some(refused)) => Err(refused.to_string()),
        _ => Ok(()),
    }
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
        refused_records: Vec::new(),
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
                refused_records: &mut admitted.refused_records,
            },
        )?
        else {
            refuse_batch_when_asked(batch, &admitted.refused_records)?;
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
        // An outside quality score is stored by the quality path alone
        // (MEDULLA-UNIFIED-DATA-PLANE-R762.8): its score node is the record's one
        // node, lowered in the native QualityEvaluate shape. The generic entity
        // write of the mapped class would store a second QualityScore node per
        // record beside it, so the generic path keeps the raw evidence (blob
        // ledger, receipt, class report) and writes no node, lineage or policy
        // for the record. Every other class is unaffected.
        let quality_record = resolved
            .entities
            .get(&record.mapping_reference)
            .is_some_and(|mapping| {
                quality::is_quality_class(&mapping.schema_mapping.ontology_class)
            });
        if !quality_record {
            admitted
                .record_blobs
                .insert(item.lineage.object_id.clone(), item.blob.clone());
        }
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
        if quality_record {
            continue;
        }
        // What was derived from a document says nothing of a marking it gets later, so it goes.
        let node_id = item.lineage.object_id.as_str();
        if matches!(&item.method, Method::AddNode { properties_msgpack, .. }
            if medulla_graph_core::row_markings::missing_markings(properties_msgpack, &BTreeSet::new()).is_some())
        {
            let scope = facts::chunk_facts_scope(ctx.verified);
            admitted
                .methods
                .extend(facts::remove_derived(&ctx.core, &scope, node_id)?);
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
            // Texts derived from the images of an unchanged document stay.
            let kept = Some(document.document.document_id.as_str());
            admitted.methods.extend(
                stored_pieces(&ctx.core, &document.record_node_id, kept)
                    .into_iter()
                    .filter(|node_id| !atom_node_ids.contains(node_id))
                    .map(|node_id| Method::RemoveNode { node_id }),
            );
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
        refused_records,
    } = sinks;
    let stream = record.stream.as_str();
    // Governance parses before anything is written or the node is built
    // (MEDULLA-INGEST-WORKER-R900.2): a refused record leaves no state.
    let governance = {
        let payload = record.payload.value()?;
        let outcome = payload.as_object().map_or(Ok(None), |fields| {
            governance::admit_record_governance(
                fields,
                medulla_server_api_knob_config::knob_config::knobs().ingest_retention_required,
                medulla_server_api_knob_config::knob_config::knobs().ingest_governance_set_entries,
            )
        });
        governance::count_governance(report, &outcome);
        match outcome {
            Ok(admitted) => admitted,
            Err(refusal) => {
                refused_records.push(refusal.of_record(stream, &record.record_id));
                return Ok(None);
            }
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
                    refused_records.push(RefusedSourceRecord {
                        stream: stream.to_string(),
                        record_id: record.record_id.clone(),
                        code: code.as_str().to_string(),
                        limit: None,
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
            Err(refusal) => {
                row_versions.refused += 1;
                refused_records.push(refusal.of_record(stream, &record.record_id));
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
                let held = lookups.held_row_versions.get(&node_id);
                // Other readers hold at once, also when the row itself did not change, unless an
                // access batch has set the readers since.
                let changed = held.filter(|held| {
                    governance
                        .as_ref()
                        .is_some_and(|sent| held.access_differs(&sent.properties))
                });
                let admitted =
                    match row_version::admit_row_version(held, &member, &evidence_digest, &ids) {
                        Ok(row_version::RowVersionOutcome::Replay) if changed.is_some() => {
                            row_version::admit_row_version(None, &member, &evidence_digest, &ids)
                                .map(|outcome| outcome.superseding(changed))
                        }
                        other => other,
                    };
                match admitted {
                    Err(refusal) => {
                        row_versions.refused += 1;
                        refused_records.push(refusal.of_record(stream, &record.record_id));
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
        properties.insert(
            medulla_graph_core::row_markings::TEXT_VERSION_KEY.into(),
            document.document.document_id.clone().into(),
        );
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
