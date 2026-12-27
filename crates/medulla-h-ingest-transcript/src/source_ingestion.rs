//! RF-ADR-009 native raw-source ingestion preparation.
//!
//! This module owns CaptureRaw -> AdmitRaw -> ValidateBatch -> MapBatch.  The
//! existing ChangeEnvelope commit authority owns the final IngestBatch step, so
//! there is one graph mutation path and one cursor compare-and-swap authority.
//! The served `prepare` entry point and the record admission that needs the
//! document, paper and media-derivation modules live in the crate above this one.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

// MEDULLA-CONTRACT-R077.3: the trait is needed only where the connector-pack
// resolver compiles — `resolve_mappings` and its receipt types, all under
// `all(redb, blob)` — and `connector_pack` itself sits behind the `redb`
// feature of medulla-persistence-catalog-ledgers. An ungated import here
// failed every feature-less build of this crate (E0432), which in turn broke
// the scoped `cargo test -p medulla-h-ingest --lib` proofs in tests/sdlc.
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_server_blob::blob::BlobStateExt;
#[cfg(not(all(feature = "redb", feature = "blob")))]
use medulla_source_types_machine::source_ingestion::SourceIngestionRequest;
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
    source_ingestion::SourceIngestionMode, source_ingestion::SourceMappingReceipt,
    source_ingestion::SourceRelationshipTombstoneReceipt, source_ingestion::SourceTombstoneReceipt,
};
use medulla_types_contract::contract::Digest256;
use tokio::sync::RwLock;

#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
#[cfg(all(feature = "blob", feature = "redb"))]
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_server_api_knob_config::carrier::CarrierAuthority;

#[cfg(all(feature = "redb", feature = "blob"))]
use medulla_h_ingest_source::source_ingestion::{facts, governance, permissions, row_version};

#[cfg(all(feature = "redb", feature = "blob"))]
pub mod media_tag;
#[cfg(all(feature = "redb", feature = "blob"))]
pub mod previous_release;
#[cfg(all(feature = "redb", feature = "blob"))]
pub mod proposals;
#[cfg(all(feature = "redb", feature = "blob"))]
pub mod quality;
// The sweep lowers a Document delete through `crate::document_delete`, so it needs that
// module's features as well.
#[cfg(all(
    feature = "redb",
    feature = "blob",
    feature = "query",
    feature = "modality-serving"
))]
pub mod sweep;
#[cfg(all(feature = "redb", feature = "blob"))]
pub mod transcript;

/// The request scope and server resources one `SourceIngest` call is prepared against.
pub struct PrepareContext<'a> {
    /// The shared server state the persistence, agent library and blob cursors are read from.
    pub state: &'a Arc<RwLock<ServerState>>,
    /// The request id the answer carries.
    pub request_id: u64,
    /// The graph the batch is written to.
    pub graph_name: &'a str,
    /// The verified tenant every node id and policy of the batch is scoped to.
    pub tenant_scope: &'a str,
    /// The verified caller the batch is authorized and committed as.
    pub verified: &'a VerifiedRequestContext,
    /// The graph version the batch is prepared at.
    pub graph_version: u64,
    /// The placement epoch the write is fenced by.
    pub placement_epoch: u64,
    /// The fencing token of the write, when the graph carries one.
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

/// A batch prepared for the change-envelope commit, with everything its receipt reports.
pub struct PreparedSourceIngestion {
    /// The change envelope that commits the batch.
    pub envelope: medulla_protocol_types::change_envelope::ChangeEnvelope,
    /// The digest of the submitted batch.
    pub batch_digest: Digest256,
    /// The sync mode of the batch: full, delta or reconcile.
    pub mode: SourceIngestionMode,
    /// The connector mappings the batch was mapped with.
    pub mappings: Vec<SourceMappingReceipt>,
    /// The raw record blobs admitted for the batch.
    pub raw_admissions: Vec<RawAdmissionReceipt>,
    /// The raw relationship blobs admitted for the batch.
    pub relationship_raw_admissions: Vec<RawRelationshipAdmissionReceipt>,
    /// The records the batch withdraws.
    pub tombstones: Vec<SourceTombstoneReceipt>,
    /// The relationships the batch withdraws.
    pub relationship_tombstones: Vec<SourceRelationshipTombstoneReceipt>,
    /// The provider checkpoint the stream advances to when the batch commits.
    pub accepted_checkpoint: medulla_source_types_machine::source_ingestion::SourceCheckpoint,
    /// The digest of the stream's live record set after the batch, when it is known.
    pub live_set_digest: Option<Digest256>,
    /// The digest of the stream's live relationship set after the batch, when it is known.
    pub relationship_live_set_digest: Option<Digest256>,
    /// Records, relationships and permission updates this batch changes.
    pub affected_count: u64,
    /// Relationships this batch upserts.
    pub relationship_count: u64,
    /// Records this batch withdraws.
    pub tombstoned_count: u64,
    /// Relationships this batch withdraws.
    pub relationship_tombstoned_count: u64,
    /// The governance evidence the batch's records carried.
    pub governance: medulla_ingestion_types::source_governance::GovernanceReport,
    /// Row-version evidence stored, superseded and refused by this batch
    /// (MEDULLA-INGEST-WORKER-R901.5).
    pub row_versions: medulla_ingestion_types::source_governance::RowVersionReport,
    /// Near-duplicate documents linked by this batch (MEDULLA-INGEST-WORKER-R702.4).
    pub documents: medulla_source_types_machine::source_document::DocumentReport,
    /// The visual units the batch's documents list for the worker (MEDULLA-INGEST-WORKER-R922.3).
    pub visual: Vec<medulla_source_types_machine::source_document::DocumentVisualUnits>,
    /// Papers this batch refused (MEDULLA-MEDIA-VOCAB-R002.5.5).
    pub papers: medulla_types_contract::paper_ingest::PaperReport,
    /// Every record the batch refused, with its reason (MEDULLA-INGEST-WORKER-R900.7).
    pub refused_records: Vec<medulla_ingestion_types::source_governance::RefusedSourceRecord>,
    /// Per-unit outcomes and links of a `facts` batch (R701.5, R701.7); empty for every
    /// other kind.
    pub facts: medulla_ingestion_types::extracted_fact::FactReport,
    /// The nodes whose entailments the receipt counts after the commit (R921.6).
    pub entailment_focus: Vec<String>,
    /// The chunks of the documents this batch stored as originals, each `chunk:<document id>:<ordinal>`
    /// (MEDULLA-INGEST-WORKER-R921.4); empty for every other kind.
    pub new_chunks: Vec<String>,
    /// Counts of an `access` batch (R902.5); `None` for every other kind.
    pub access: Option<medulla_ingestion_types::source_governance::AccessReport>,
    /// Evidence of an `enumeration` batch (R903.5); `None` for every other kind.
    pub reconcile: Option<medulla_ingestion_types::source_governance::ReconcileReport>,
    /// Evidence of a `containers` batch (R904.5); `None` for every other kind.
    pub containers: Option<medulla_ingestion_types::source_governance::ContainerReport>,
    /// Evidence of a `transcripts` batch (R003.17); `None` for every other kind.
    pub transcript: Option<medulla_source_types_machine::source_transcript::TranscriptReceipt>,
    /// What the batch did to each ontology class, keyed by label (MEDULLA-INGEST-WORKER-R606.5).
    pub class_reports: BTreeMap<String, medulla_types::ingest_materialize::IngestBatchReport>,
    /// The graph version the commit produces.
    pub committed_graph_version: u64,
    /// Set when the batch is quarantined instead of accepted: the envelope then
    /// stores restricted evidence only (MEDULLA-INGEST-WORKER-R003.10.1) and
    /// `finish` answers with this receipt (R003.11).
    pub quarantine: Option<medulla_source_types_machine::source_document::QuarantineReceipt>,
    /// Drift of each approved stream of the batch (R714); empty on a replay.
    pub drift: Vec<medulla_source_types_machine::source_ingestion::StreamDrift>,
    /// The column values that entered the embedding set and the columns that
    /// did not (R079.4, R079.6); replayed from the committed receipt.
    pub embedding_set: medulla_h_ingest_repository::ingestion_admission::EmbeddingSet,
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

/// Answer a `SourceIngestStatus` request from the stream's stored live-set marker.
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

/// Refuse a `SourceIngestStatus` request: a build without redb and blob support has no stream state.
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

#[cfg(all(feature = "redb", feature = "blob"))]
pub use transcript::conversation_of;

/// The conversation a transcripts batch carries: a build without redb and blob support
/// ingests no batch, so it has none (MEDULLA-DECISION-ENGINE-R617.3).
#[cfg(not(all(feature = "redb", feature = "blob")))]
pub fn conversation_of(
    _tenant: &str,
    _request: &SourceIngestionRequest,
) -> Result<Option<medulla_work_types::memory::ConversationRecord>, String> {
    Ok(None)
}

/// `prepare` dispatches on the batch kind: `Records` has the record admission path,
/// `Access` and `Groups` the permission path (MEDULLA-INGEST-WORKER-R902.3), `Containers`
/// the container path (MEDULLA-INGEST-WORKER-R904.3); the other kinds have no admission
/// path until their owning rows add one.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn admit_kind(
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
pub fn require_provenance(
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

/// Decode the JSON items of a permission batch and check each one with `validate`.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn decode_permission_items<T: serde::de::DeserializeOwned>(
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
pub async fn read_held_concepts(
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
pub async fn read_held_containers(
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
pub async fn read_held_chunk(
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
pub async fn read_held_claims(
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
pub async fn read_held_pairs(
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

/// The node ids of the records of `batch` whose payload carries `_row_version`
/// (MEDULLA-INGEST-WORKER-R901.2).
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn row_version_node_ids(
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
pub async fn read_held_row_versions(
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
pub async fn read_held_records(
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

/// The wall clock in milliseconds that permission updates are stamped with.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn permission_clock_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

/// The reports a permission batch receipt carries.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct PermissionReports<'a> {
    /// Counts of an `access` batch; `None` for every other kind.
    pub access: Option<medulla_ingestion_types::source_governance::AccessReport>,
    /// Evidence of an `enumeration` batch; `None` for every other kind.
    pub reconcile: Option<&'a medulla_ingestion_types::source_governance::ReconcileReport>,
    /// Evidence of a `containers` batch; `None` for every other kind.
    pub containers: Option<&'a medulla_ingestion_types::source_governance::ContainerReport>,
    /// Evidence of a `transcripts` batch; `None` for every other kind.
    pub transcript: Option<&'a medulla_source_types_machine::source_transcript::TranscriptReceipt>,
    /// Per-unit outcomes and links of a `facts` batch.
    pub facts: &'a medulla_ingestion_types::extracted_fact::FactReport,
    /// Atoms of derived text a `derived_fragments` batch wrote (MEDULLA-INGEST-WORKER-R922.5).
    pub atoms_derived: u64,
    /// Every item the batch refused.
    pub refused_records: &'a [medulla_ingestion_types::source_governance::RefusedSourceRecord],
}

/// The receipt node of a permission batch; it carries the replay fields of a record
/// receipt with empty record sections.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn permission_receipt_method(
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
        refused_records,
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
        "refused_records": refused_records,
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
pub fn admitted_embedding_set(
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

/// Refuse a caller that does not hold `source:ingest`.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn authorize_ingestion(ctx: &PrepareContext<'_>) -> Result<(), String> {
    if ctx.verified.allows_method("source:ingest", true) {
        Ok(())
    } else {
        Err("ACCESS_DENIED: source ingestion requires source:ingest".into())
    }
}

/// Refuse an empty authoritative live set unless the caller holds `source:reconcile-empty`.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn authorize_empty_reconciliation(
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

/// The server stores a batch is admitted into.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct IngestionResources {
    /// The agent library store the connector packs are read from.
    pub agent_library: Arc<medulla_persistence_records::agent_library::AgentLibraryStore>,
    /// The blob cursors raw records are admitted into.
    pub blob: Arc<medulla_server_blob::blob::BlobCursors>,
}

/// Everything record admission produced for one batch, before the envelope is built.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct AdmittedRecords {
    /// The raw record blobs admitted.
    pub raw_admissions: Vec<RawAdmissionReceipt>,
    /// The raw relationship blobs admitted.
    pub relationship_raw_admissions: Vec<RawRelationshipAdmissionReceipt>,
    /// The blobs the envelope carries, keyed by blob id.
    pub blobs:
        BTreeMap<String, medulla_protocol_types_result_contract::change_envelope::BlobReference>,
    /// The raw blob each record node of the batch carries, keyed by node id: the real content
    /// digest the blob ledger holds (MEDULLA-MEDIA-VOCAB-R650.3).
    pub record_blobs:
        BTreeMap<String, medulla_protocol_types_result_contract::change_envelope::BlobReference>,
    /// The graph methods the batch commits.
    pub methods: Vec<Method>,
    /// The lineage records of the admitted nodes.
    pub lineage: Vec<medulla_protocol_types_result_contract::change_envelope::LineageRecord>,
    /// The policy records of the admitted nodes.
    pub policies: Vec<medulla_protocol_types_result_contract::change_envelope::PolicyRecord>,
    /// Records the batch withdraws.
    pub tombstone_count: usize,
    /// The governance evidence the admitted records carried.
    pub governance: medulla_ingestion_types::source_governance::GovernanceReport,
    /// Row-version evidence stored, superseded and refused by the batch.
    pub row_versions: medulla_ingestion_types::source_governance::RowVersionReport,
    /// The papers refused by their identity, receipt or provenance checks (R002.5.5).
    pub papers: medulla_types_contract::paper_ingest::PaperReport,
    /// Every record the batch refused, with its reason (MEDULLA-INGEST-WORKER-R900.7).
    pub refused_records: Vec<medulla_ingestion_types::source_governance::RefusedSourceRecord>,
    /// What the batch did to each ontology class, keyed by class name (R606.5).
    pub class_reports: BTreeMap<String, medulla_types::ingest_materialize::IngestBatchReport>,
}

/// The connector mappings a batch resolved through the verified tenant's packs.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct ResolvedIngestionMappings {
    /// The entity mapping of each stream, keyed by stream.
    pub entities: BTreeMap<
        String,
        medulla_persistence_catalog_ledgers::connector_pack::ResolvedConnectorSchemaMapping,
    >,
    /// The relationship mapping of each relation reference.
    pub relationships: BTreeMap<
        String,
        medulla_persistence_catalog_ledgers::connector_pack::ResolvedConnectorRelationshipMapping,
    >,
    /// The receipt of each resolved mapping.
    pub receipts: Vec<SourceMappingReceipt>,
    /// The pack entry revision the mappings were resolved at, when one was read.
    pub entry_revision: Option<u64>,
}

/// What a batch withdraws and the live-set marker it writes.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct ReconciliationPlan {
    /// The records the batch withdraws.
    pub tombstones: Vec<SourceWithdrawal>,
    /// The relationships the batch withdraws.
    pub relationship_tombstones: Vec<PlannedRelationshipTombstone>,
    /// The digest of the live record set after the batch, when it is known.
    pub live_set_digest: Option<Digest256>,
    /// The digest of the live relationship set after the batch, when it is known.
    pub relationship_live_set_digest: Option<Digest256>,
    /// The method that writes the stream's live-set marker.
    pub marker: Option<Method>,
    /// The node id of the stream's live-set marker.
    pub marker_id: String,
    /// The mapping revision the batch is committed at.
    pub entry_revision: u64,
}

/// The configured graph persistence, or a refusal when none is configured.
#[cfg(all(feature = "redb", feature = "blob"))]
pub async fn load_persistence(
    ctx: &PrepareContext<'_>,
) -> Result<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>, String> {
    let state = ctx.state.read().await;
    state.persistence.clone().ok_or_else(|| {
        "SOURCE_INGESTION_UNAVAILABLE: graph persistence is not configured".to_string()
    })
}

/// The agent library and blob cursors, or a refusal when either is not configured.
#[cfg(all(feature = "redb", feature = "blob"))]
pub async fn load_resources(ctx: &PrepareContext<'_>) -> Result<IngestionResources, String> {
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

/// Resolve the batch's connector mappings through the verified tenant's packs.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn resolve_mappings(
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

/// The stored live-set marker of one source stream.
#[cfg(all(feature = "redb", feature = "blob"))]
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLiveSetMarker {
    /// The marker's node type.
    #[serde(rename = "type")]
    pub node_type: String,
    /// The connector the stream belongs to.
    pub connector: String,
    /// The stream the marker describes.
    pub stream: String,
    /// The records live in the stream.
    pub live_ids: Vec<SourceEntityRef>,
    /// The relationships live in the stream.
    pub live_relationships: Vec<SourceLiveRelationship>,
    /// The digest of the live record set, when it is known.
    pub live_set_digest: Option<Digest256>,
    /// The digest of the live relationship set, when it is known.
    pub relationship_live_set_digest: Option<Digest256>,
    /// The stream's accepted provider checkpoint.
    pub checkpoint: medulla_source_types_machine::source_ingestion::SourceCheckpoint,
    /// The digest of the accepted checkpoint.
    pub checkpoint_digest: Digest256,
    /// The digest of the batch that last wrote the marker.
    pub batch_digest: Digest256,
    /// The receipt id of the batch that last wrote the marker.
    pub receipt_id: String,
    /// The graph version that batch committed.
    pub committed_graph_version: u64,
    /// The mapping revision that batch was committed at.
    pub mapping_revision: u64,
    /// The owner, the tenant and who first moved the stream, as the commit chokepoint stamps them
    /// (MEDULLA-IDENTITY-R760.6). Read, never written: the stamps are the engine's.
    #[serde(default, rename = "_brought_in_by", skip_serializing)]
    _stamped_bringer: Option<String>,
    #[serde(default, rename = "_owner_id", skip_serializing)]
    _stamped_owner: Option<String>,
    #[serde(default, rename = "tenant", skip_serializing)]
    _stamped_tenant: Option<String>,
}

/// One relationship live in a source stream.
#[cfg(all(feature = "redb", feature = "blob"))]
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceLiveRelationship {
    /// The relationship's canonical id.
    pub relationship_id: String,
    /// The relationship's source record.
    pub source: SourceEntityRef,
    /// The relationship's target record.
    pub target: SourceEntityRef,
}

/// A relationship a batch withdraws and why.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct PlannedRelationshipTombstone {
    /// The withdrawn relationship.
    pub relationship: SourceLiveRelationship,
    /// Why the relationship is withdrawn.
    pub reason: String,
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
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceRelationshipMarker {
    #[serde(rename = "type")]
    node_type: String,
    relationship_id: String,
    source_id: String,
    target_id: String,
    relation_reference: String,
    raw_digest: Digest256,
    /// The owner and tenant the commit chokepoint stamps on every node it creates
    /// (MEDULLA-IDENTITY-R760.6). Read, never written, and never part of the marker's
    /// identity: the stamp is the engine's.
    #[serde(default, rename = "_owner_id", skip_serializing)]
    _stamped_owner: Option<String>,
    #[serde(default, rename = "tenant", skip_serializing)]
    _stamped_tenant: Option<String>,
}

#[cfg(all(feature = "redb", feature = "blob"))]
impl PartialEq for SourceRelationshipMarker {
    fn eq(&self, other: &Self) -> bool {
        self.node_type == other.node_type
            && self.relationship_id == other.relationship_id
            && self.source_id == other.source_id
            && self.target_id == other.target_id
            && self.relation_reference == other.relation_reference
            && self.raw_digest == other.raw_digest
    }
}

#[cfg(all(feature = "redb", feature = "blob"))]
impl Eq for SourceRelationshipMarker {}

/// Plan the batch's withdrawals against the stream's stored live-set marker.
#[cfg(all(feature = "redb", feature = "blob"))]
pub async fn reconcile_batch(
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
        _stamped_bringer: None,
        _stamped_owner: None,
        _stamped_tenant: None,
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
pub async fn stream_content_digest(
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

/// The node id of the live-set marker of the batch's stream.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn source_marker_id(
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

/// The policy subject digest of a tenant's source records.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn policy_subject(tenant: &str) -> Result<String, String> {
    Digest256::framed(
        b"eg/source-ingestion-policy-subject/v1",
        &[tenant.as_bytes()],
    )
    .map(|digest| digest.to_hex())
}

/// What the paper checks read before any record is admitted (MEDULLA-MEDIA-VOCAB-R002.5).
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct PaperLookups {
    /// The paper classes the graph's schema declares.
    pub classes: Arc<BTreeSet<String>>,
    /// Node ids of the papers the batch holds and of the cited papers the graph holds.
    pub known: BTreeSet<String>,
}

/// The reports one record admission adds to.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct AdmissionSinks<'a> {
    /// The governance report the admission adds to.
    pub report: &'a mut medulla_ingestion_types::source_governance::GovernanceReport,
    /// The row-version report the admission adds to.
    pub row_versions: &'a mut medulla_ingestion_types::source_governance::RowVersionReport,
    /// The paper report the admission adds to.
    pub papers: &'a mut medulla_types_contract::paper_ingest::PaperReport,
    /// The refused records the admission adds to.
    pub refused_records:
        &'a mut Vec<medulla_ingestion_types::source_governance::RefusedSourceRecord>,
}

/// What relationship admission reads: the request, the batch and the resolved mappings.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct RelationshipAdmissionContext<'a, 'ctx> {
    /// The request scope.
    pub ctx: &'a PrepareContext<'ctx>,
    /// The batch whose relationships are admitted.
    pub batch: &'a medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    /// The carrier authority raw blobs are admitted under.
    pub authority: &'a CarrierAuthority,
    /// The blob cursors raw blobs are admitted into.
    pub blob: &'a Arc<medulla_server_blob::blob::BlobCursors>,
    /// The batch's resolved mappings.
    pub resolved: &'a ResolvedIngestionMappings,
    /// The tenant's policy subject digest.
    pub policy_subject: &'a str,
    /// The graph persistence the endpoints are read from.
    pub persistence: &'a dyn medulla_server_api::api::persistence::PersistenceBackend,
    /// The storage name of the request graph.
    pub graph_fname: &'a str,
}

/// Admit the batch's relationships as typed edges, with their raw blobs, lineage and policies.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn admit_relationships(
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
                normalize_label(stored_class(&mapping.schema_mapping.ontology_class)),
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
            _stamped_owner: None,
            _stamped_tenant: None,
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

/// Compare the node label of an endpoint with the class its relation declares. Both sides are
/// labels, so an endpoint of the same batch and a stored one are judged alike.
#[cfg(all(feature = "redb", feature = "blob"))]
fn validate_relationship_endpoint_type(
    actual_type: &str,
    expected_type: &str,
    entity: &SourceEntityRef,
) -> Result<(), String> {
    if actual_type == normalize_label(expected_type) {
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
        // No text is current any more, so no piece of it is read.
        (medulla_graph_core::row_markings::TEXT_VERSION_KEY): null,
    });
    Ok(Method::CompareAndSetNodeFields {
        node_id: node_id.to_string(),
        conditions_msgpack: rmp_serde::to_vec_named(&serde_json::json!({}))
            .map_err(|error| format!("source tombstone condition encoding failed: {error}"))?,
        updates_msgpack: rmp_serde::to_vec_named(&updates)
            .map_err(|error| format!("source tombstone encoding failed: {error}"))?,
    })
}

/// Add the delete methods, lineage and policies of the records the batch withdraws.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn admit_tombstones(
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
        admitted.methods.extend(
            stored_pieces(&ctx.core, &node_id, None)
                .into_iter()
                .map(|node_id| Method::RemoveNode { node_id }),
        );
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

/// The text pieces the graph holds of the document `node_id`, except those of the version `kept`
/// of its text.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn stored_pieces(
    core: &medulla_graph_core::graph::GraphCore,
    node_id: &str,
    kept: Option<&str>,
) -> Vec<String> {
    let mut pieces = core.get_predecessors(node_id).unwrap_or_default();
    pieces.retain(|id| {
        core.get_node_properties(id).is_some_and(|row| {
            medulla_graph_core::row_markings::piece_of(&row).is_some_and(|piece| {
                piece.document_id() == Some(node_id) && (kept.is_none() || piece.version() != kept)
            })
        })
    });
    pieces.sort_unstable();
    pieces.dedup();
    pieces
}

/// Add the delete methods, lineage and policies of the relationships the batch withdraws.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn admit_relationship_tombstones(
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

/// The receipt of each record the batch withdraws.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn tombstone_receipts(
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

/// The receipt of each relationship the batch withdraws.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn relationship_tombstone_receipts(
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

/// One admitted record: its raw blob, its graph methods, lineage and policy.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct AdmittedRecord {
    /// The hex content digest of the raw record.
    pub raw_digest_hex: String,
    /// The content digest of the raw record.
    pub raw_digest: Digest256,
    /// The raw record's blob reference.
    pub blob: medulla_protocol_types_result_contract::change_envelope::BlobReference,
    /// The stored source text and table of contents of a text source
    /// (MEDULLA-DECISION-ENGINE-R153.3); empty for any other record.
    pub toc_blobs: Vec<medulla_protocol_types_result_contract::change_envelope::BlobReference>,
    /// The method that upserts the record's node.
    pub method: Method,
    /// The `inContainer` edge of a record whose `container_id` property names a
    /// container (MEDULLA-INGEST-WORKER-R904.3).
    pub container_edge: Option<Method>,
    /// The entity nodes and edges of a bookmark record, or the stub nodes and `cites` edges of a paper
    /// record (MEDULLA-MEDIA-VOCAB-R001.102.2, R002.5.3).
    pub extra_nodes: Vec<(String, Method)>,
    /// The extra edges the record adds.
    pub extra_edges: Vec<Method>,
    /// The record's lineage record.
    pub lineage: medulla_protocol_types_result_contract::change_envelope::LineageRecord,
    /// The record's policy record.
    pub policy: medulla_protocol_types_result_contract::change_envelope::PolicyRecord,
}

/// Where a batch's raw blobs are admitted: the carrier authority and its blob cursors.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct BlobTarget<'a> {
    /// The carrier authority blobs are admitted under.
    pub authority: &'a CarrierAuthority,
    /// The blob cursors blobs are admitted into.
    pub blob: &'a Arc<medulla_server_blob::blob::BlobCursors>,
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
pub fn stage_source_toc(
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

/// Admit raw bytes to the blob store under the carrier authority and return their hex digest.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn admit_raw(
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

/// The blob reference of an admitted raw blob.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn raw_blob_reference(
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
pub struct ReceiptReports<'a> {
    /// The governance evidence of the batch.
    pub governance: medulla_ingestion_types::source_governance::GovernanceReport,
    /// The row-version evidence of the batch.
    pub row_versions: medulla_ingestion_types::source_governance::RowVersionReport,
    /// The papers the batch refused.
    pub papers: &'a medulla_types_contract::paper_ingest::PaperReport,
    /// Every record the batch refused.
    pub refused_records: &'a [medulla_ingestion_types::source_governance::RefusedSourceRecord],
    /// The near-duplicate documents the batch linked.
    pub documents: medulla_source_types_machine::source_document::DocumentReport,
    /// The visual units the batch's documents list.
    pub visual: Vec<medulla_source_types_machine::source_document::DocumentVisualUnits>,
}

/// The raw admissions a batch's receipt lists.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct RawAdmissions<'a> {
    /// The raw record admissions.
    pub records: &'a [RawAdmissionReceipt],
    /// The raw relationship admissions.
    pub relationships: &'a [RawRelationshipAdmissionReceipt],
}

/// The receipt node of an accepted batch.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn receipt_method(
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
        refused_records,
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
        "refused_records": refused_records,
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

/// Leave out each new edge the graph holds already with the same properties. A graph keeps every
/// edge it is given, so a record that is sent again would double its links. An edge whose ends or
/// whose predecessor the batch itself removes is written.
#[cfg(all(feature = "redb", feature = "blob"))]
fn leave_out_held_edges(core: &medulla_graph_core::graph::GraphCore, methods: &mut Vec<Method>) {
    let removed: BTreeSet<String> = methods
        .iter()
        .flat_map(|method| match method {
            Method::RemoveNode { node_id } => vec![node_id.clone()],
            Method::RemoveEdge { source_id, .. } | Method::InvalidateEdge { source_id, .. } => {
                vec![source_id.clone()]
            }
            _ => Vec::new(),
        })
        .collect();
    methods.retain(|method| {
        let Method::AddEdge {
            source_id,
            target_id,
            properties_msgpack,
        } = method
        else {
            return true;
        };
        removed.contains(source_id)
            || removed.contains(target_id)
            || !core
                .get_edge_properties(source_id, target_id)
                .contains(properties_msgpack)
    });
}

/// Compile the batch's methods into one mutation batch under the request's write scope.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn compile_mutation(
    ctx: &PrepareContext<'_>,
    batch_id: &str,
    mut methods: Vec<Method>,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatch, String> {
    medulla_row_guards::ingest_rows::name_who_brought_in(
        ctx.core.as_ref(),
        ctx.verified.agent_id(),
        &mut methods,
    )?;
    leave_out_held_edges(ctx.core.as_ref(), &mut methods);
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

/// What a batch's change envelope is built from.
#[cfg(all(feature = "redb", feature = "blob"))]
pub struct EnvelopeContents {
    /// The digest of the batch.
    pub batch_digest: Digest256,
    /// The compiled mutation batch.
    pub mutation: medulla_protocol_types::mutation_batch::MutationBatch,
    /// The blobs the envelope carries, keyed by blob id.
    pub blobs:
        BTreeMap<String, medulla_protocol_types_result_contract::change_envelope::BlobReference>,
    /// The policy records the envelope carries.
    pub policies: Vec<medulla_protocol_types_result_contract::change_envelope::PolicyRecord>,
    /// The lineage records the envelope carries.
    pub lineage: Vec<medulla_protocol_types_result_contract::change_envelope::LineageRecord>,
    /// The mapping revision the batch is committed at.
    pub mapping_revision: u64,
    /// The stream's live-set marker id: the content-version object every batch
    /// to this stream advances.
    pub stream_object_id: String,
    /// The content digest of the stream's prior batch; `None` for the first batch.
    pub previous_stream_digest: Option<String>,
}

/// Build and validate the change envelope of a batch.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn build_envelope(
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

/// Turn the commit response of a prepared batch into its `SourceIngest` receipt.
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
    } else if !prepared.refused_records.is_empty() {
        SourceIngestionDisposition::CommittedWithRefusals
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
        refused_records: prepared.refused_records,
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
pub fn quarantine_node_id(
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
pub struct QuarantineInputs<'a> {
    /// The quarantined batch.
    pub batch: &'a medulla_source_types_machine::source_ingestion::SourceIngestionBatch,
    /// The digest of the batch.
    pub batch_digest: Digest256,
    /// The batch id.
    pub batch_id: &'a str,
    /// Why the batch is quarantined.
    pub error: &'a DocumentIngestError,
    /// The mapping revision the batch was resolved at.
    pub mapping_revision: u64,
    /// The parked `DeadLetterItem` of a drift quarantine (MEDULLA-TYPED-PACKS-R715).
    pub dead_letter: Option<serde_json::Value>,
    /// The `DriftEvidenceRecord` of a drift quarantine: the report and inferred shape of each
    /// quarantined stream (MEDULLA-TYPED-PACKS-R806).
    pub drift_evidence: Option<serde_json::Value>,
    /// The stream's live-set marker id; the content version is keyed by it.
    pub stream_object_id: String,
    /// The content digest of the stream's prior batch; `None` for the first batch.
    pub previous_stream_digest: Option<String>,
    /// The stream's accepted checkpoint, unchanged by this batch; `None` for the first batch.
    pub prior_accepted_checkpoint: Option<SourceCheckpoint>,
    /// The graph version the quarantine commit produces.
    pub committed_graph_version: u64,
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
            refused_records: Vec::new(),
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
pub fn quarantine_prepared(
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
    // The content version names the node this envelope writes, not the stream
    // marker: the commit path versions content_version.object_id, so a version
    // left on the marker would advance the stream's source version to the
    // quarantined batch's checkpoint and refuse the next batch chaining the
    // same provider checkpoint (R003.10.1: no checkpoint advance).
    envelope.content_version.object_id = node_id.clone();
    envelope.content_version.previous_digest = None;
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

/// The stored quarantine receipt of a replayed batch, or `None` when the stored
/// envelope is an accepted batch (MEDULLA-INGEST-WORKER-R003.11). The replay
/// reads the evidence node the first attempt committed and never resets the
/// source checkpoint.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn replay_quarantine(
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

/// Rebuild the prepared batch of a committed replay from its stored envelope.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn prepared_replay(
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
        refused_records: replay_optional_receipt_value(&receipt, "refused_records")?,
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

/// The class a record is stored under: a proposed class (`proposal:<id>#<name>`) keeps only
/// its own class name.
#[cfg(all(feature = "redb", feature = "blob"))]
fn stored_class(ontology_class: &str) -> &str {
    proposals::proposal_class(ontology_class).map_or(ontology_class, |(_, class_name)| class_name)
}

/// The node properties of a record mapped through its connector mapping.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn mapped_properties(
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
    let ontology_class = stored_class(ontology_class);
    let payload = record.payload.value()?;
    let source = payload
        .as_object()
        .ok_or_else(|| "source record payload must be an object".to_string())?;
    let mut mapped = serde_json::Map::new();
    mapped.insert("type".into(), normalize_label(ontology_class).into());
    // MEDULLA-INGEST-WORKER-R606.2 (amendment 2026-12-17): the label above is the node's class
    // name; a mapped class that is an absolute IRI is also kept whole as the node's asserted
    // class (`source_class_iri`, a provenance stamp beside `source_stream`, never a label key),
    // which served SPARQL types the node with under the identity projection (`?x a <class>`),
    // where a bare label names no class.
    if ontology_class.contains("://") || ontology_class.starts_with("urn:") {
        mapped.insert(SOURCE_CLASS_IRI.into(), ontology_class.into());
    }
    let mut targets: BTreeSet<String> = [
        "type",
        SOURCE_CLASS_IRI,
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

/// The property that keeps a record's mapped class IRI whole beside its short `type` label
/// (MEDULLA-INGEST-WORKER-R606.2). It is not a label key, so label scans never see it.
pub const SOURCE_CLASS_IRI: &str = "source_class_iri";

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

/// The node id of a source record, scoped to its tenant, connector and stream.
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

/// A prefixed id digested from a domain and four identity parts.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn source_scoped_id(prefix: &str, domain: &[u8], parts: [&str; 4]) -> Result<String, String> {
    let framed = parts.map(str::as_bytes);
    Ok(format!(
        "{prefix}:{}",
        Digest256::framed(domain, &framed)?.to_hex()
    ))
}

/// The lineage digest of a value.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn short_digest(value: &str) -> Result<String, String> {
    Ok(Digest256::framed(b"eg/source-lineage-id/v1", &[value.as_bytes()])?.to_hex())
}

#[cfg(all(feature = "redb", feature = "blob"))]
fn relationship_lineage_digest(value: &str) -> Result<String, String> {
    Ok(Digest256::framed(b"eg/source-relationship-lineage-id/v1", &[value.as_bytes()])?.to_hex())
}

/// The upsert policy record of a source node.
#[cfg(all(feature = "redb", feature = "blob"))]
pub fn policy(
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
        source_ingestion::SourceIngestionRequest, source_ingestion::SourceJson,
        source_ingestion::SourceRecord, source_ingestion::SourceRecordProvenance,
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

    // spec: MEDULLA-INGEST-WORKER-R003.15
    #[test]
    fn a_record_sent_again_adds_no_second_edge() {
        let blob = |value: serde_json::Value| rmp_serde::to_vec_named(&value).unwrap();
        let edge = |target: &str, relationship: &str| Method::AddEdge {
            source_id: "message".into(),
            target_id: target.into(),
            properties_msgpack: blob(serde_json::json!({ "relationship": relationship })),
        };
        let core = medulla_graph_core::graph::GraphCore::new();
        for node in ["message", "thread", "concept"] {
            core.add_node(node.into(), blob(serde_json::json!({})));
        }
        let held = blob(serde_json::json!({"relationship": "partOf"}));
        core.add_edge("message".into(), "thread".into(), held)
            .unwrap();
        let sent = || {
            vec![
                edge("thread", "partOf"),
                edge("thread", "follows"),
                edge("concept", "partOf"),
            ]
        };
        let mut again = sent();
        leave_out_held_edges(&core, &mut again);
        let text = |methods: &[Method]| format!("{methods:?}");
        assert_eq!(text(&again), text(&sent()[1..]));
        // A batch that takes the end away writes the edge anew.
        let mut anew = vec![Method::RemoveNode {
            node_id: "thread".into(),
        }];
        anew.extend(sent());
        let all = anew.clone();
        leave_out_held_edges(&core, &mut anew);
        assert_eq!(text(&anew), text(&all));
    }

    // spec: MEDULLA-INGEST-WORKER-R606.2
    #[test]
    fn a_mapped_iri_class_is_kept_whole_beside_the_short_label() {
        let class = "https://knuckles-team.github.io/ontology/core#Position";
        let properties = mapped_properties(
            &record(),
            class,
            &BTreeMap::new(),
            &BTreeMap::new(),
            "connector:demo#mappings/item",
            &"a".repeat(64),
            false,
        )
        .unwrap();
        assert_eq!(properties.get("type").unwrap(), "Position");
        assert_eq!(properties.get(SOURCE_CLASS_IRI).unwrap(), class);
        assert!(properties.get("node_type").is_none());
        let bare = mapped_properties(
            &record(),
            "Document",
            &BTreeMap::new(),
            &BTreeMap::new(),
            "connector:demo#mappings/item",
            &"a".repeat(64),
            false,
        )
        .unwrap();
        assert!(bare.get(SOURCE_CLASS_IRI).is_none());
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
        assert_parallel_relations("Document", "Document");
    }

    /// An endpoint of the same batch is judged by its node label, like a stored endpoint: a
    /// class of the connector's own ontology, a proposed class and a class whose name needs
    /// normalization all match the relation that declares them.
    // spec: MEDULLA-INGEST-WORKER-R606.2
    #[test]
    fn endpoints_of_the_same_batch_match_by_node_label() {
        assert_parallel_relations("https://example.org/ontology/demo#Document", "Document");
        assert_parallel_relations("proposal:p-1#Document", "Document");
        assert_parallel_relations("https://example.org/ontology/demo#edge-site", "edge-site");
    }

    #[test]
    fn an_endpoint_of_another_class_is_refused() {
        let entity = SourceEntityRef {
            stream: ResourceId::new("items").unwrap(),
            record_id: "source".into(),
        };
        let error = validate_relationship_endpoint_type("Person", "Document", &entity).unwrap_err();
        assert!(
            error.starts_with("SOURCE_RELATIONSHIP_ENDPOINT_TYPE_MISMATCH"),
            "{error}"
        );
    }

    fn assert_parallel_relations(ontology_class: &str, declared_class: &str) {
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
                        ontology_class: ontology_class.into(),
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
                        source_resource: declared_class.into(),
                        relationship: relation_type.into(),
                        target_resource: declared_class.into(),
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
            refused_records: Vec::new(),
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
