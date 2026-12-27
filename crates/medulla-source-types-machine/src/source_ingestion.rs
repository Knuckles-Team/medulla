//! Native raw-source ingestion contract (RF-ADR-009).
//!
//! Callers submit source records and an authoritative connector mapping
//! reference.  They do not submit mapping content, tenant identity, graph
//! mutations, or a pre-mapped change envelope.  The server resolves the mapping
//! under the verified tenant and owns raw CAS admission, mapping, the cursor CAS,
//! provenance and the terminal durable receipt.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use medulla_ingestion_types::source_governance::{AccessReport, GovernanceReport, ReconcileReport};
use medulla_types::ingest_materialize::{ClassReport, IngestBatchReport, MAX_CLASS_REPORTS};
use medulla_types_contract::{
    contract::BoundedVec, contract::BoundedWriter, contract::Digest256, contract::RecordBytes,
    contract::ResourceId, contract::MAX_MUTATION_ENVELOPE_BYTES, contract::MAX_RECORD_BYTES,
};

pub mod batch_kind;
pub mod column_profile;
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures;
pub mod previous_release;
#[cfg(test)]
mod tests;
pub mod web_document;

pub const SOURCE_INGESTION_CONTRACT_VERSION: u16 = 3;
pub const MAX_SOURCE_RECORDS: usize = 1_024;
pub const MAX_SOURCE_RELATIONSHIPS: usize = 4_096;
pub const MAX_SOURCE_WITHDRAWALS: usize = 1_024;
pub const MAX_AUTHORITATIVE_LIVE_IDS: usize = 16_384;
pub const MAX_SOURCE_FEATURES: usize = 1_024;
pub const MAX_SOURCE_MAPPING_RECEIPTS: usize = MAX_SOURCE_RECORDS + MAX_SOURCE_RELATIONSHIPS;
pub const MAX_MAPPING_REFERENCE_BYTES: usize = 1_024;
pub const MAX_SOURCE_TEXT_BYTES: usize = 8_192;
/// Shared Rust/generated-client digest marker. The generated Python model must
/// preserve this declaration order when producing named MessagePack.
pub const SOURCE_INGESTION_DIGEST_DOMAIN: &str = "eg/source-ingestion-batch/v3";
pub const SOURCE_INGESTION_DIGEST_PROJECTION_FIELDS: &[&str] = &[
    "connector",
    "mode",
    "strict_schema",
    "records",
    "relationships",
    "provider_checkpoint",
    "expected_previous_checkpoint",
    "authoritative_live_ids",
    "empty_authoritative_approval",
    "withdrawals",
    "kind",
    "extension",
];
/// Only these JSON-valued leaves are recursively key-sorted. Sorting their
/// containing DTO maps would destroy Rust named-struct declaration order.
pub const SOURCE_INGESTION_CANONICAL_JSON_PATHS: &[&str] = &[
    "records[*].payload",
    "relationships[*].properties",
    "provider_checkpoint.position",
    "expected_previous_checkpoint.position",
];
/// Optional leaves that Rust serde omits when absent. The top-level
/// `expected_previous_checkpoint` is deliberately not listed: an initial page
/// emits that field as MessagePack nil.
pub const SOURCE_INGESTION_OMIT_NONE_PATHS: &[&str] = &[
    "records[*].updated_at",
    "records[*].column_profiles",
    "relationships[*].properties",
    "provider_checkpoint.content_hash",
    "provider_checkpoint.watermark",
    "provider_checkpoint.pending_watermark",
    "expected_previous_checkpoint.content_hash",
    "expected_previous_checkpoint.watermark",
    "expected_previous_checkpoint.pending_watermark",
];

/// Canonical, bounded JSON used for raw record payloads and provider cursor
/// positions.  The bytes are canonical JSON (not JSON embedded in a string), so
/// object key order cannot change a batch or cursor digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceJson(RecordBytes);

impl SourceJson {
    pub fn new(value: serde_json::Value) -> Result<Self, String> {
        validate_json_depth(&value, 0)?;
        let canonical = canonical_json(value);
        let mut buffer = BoundedWriter::new(
            MAX_RECORD_BYTES,
            "source JSON exceeds the record byte limit",
        );
        serde_json::to_writer(&mut buffer, &canonical)
            .map_err(|_| "source JSON exceeds the record byte limit")?;
        Ok(Self(RecordBytes::new(buffer.into_bytes())?))
    }

    pub fn canonical_bytes(&self) -> &[u8] {
        self.0.as_slice()
    }

    pub fn value(&self) -> Result<serde_json::Value, String> {
        serde_json::from_slice(self.canonical_bytes()).map_err(|error| error.to_string())
    }
}

impl Serialize for SourceJson {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.value()
            .map_err(serde::ser::Error::custom)?
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SourceJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = medulla_types::msgpack::UniqueJsonValue::deserialize(deserializer)?.0;
        Self::new(value).map_err(serde::de::Error::custom)
    }
}

#[cfg(feature = "contract-schema")]
impl schemars::JsonSchema for SourceJson {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "SourceJson".into()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let _ = generator;
        schemars::Schema::try_from(serde_json::json!({}))
            .expect("an unconstrained JSON schema is valid")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceRecordProvenance {
    pub connector: ResourceId,
    pub adapter_kind: ResourceId,
    pub server: String,
    pub tool: String,
    pub tool_schema_sha256: Digest256,
    pub source_uri: String,
}

/// Most observed terms one proposal submission carries (MEDULLA-INGEST-WORKER-R002.3).
pub const MAX_OBSERVED_TERMS: usize = 4_096;

/// One induced ontology proposal with the terms the worker observed in the source: the
/// `Proposals` extension element (MEDULLA-INGEST-WORKER-R002.3). The worker runs the
/// model; the engine only judges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProposalSubmission {
    pub proposal: medulla_ingestion_types::ontology_proposal::OntologyProposal,
    #[serde(default)]
    pub observed_terms: Vec<String>,
    /// The sample the proposal was induced from (MEDULLA-INGEST-WORKER-R002.16); the engine
    /// links the proposal to it by a `sampled_from` edge and refuses `SAMPLE_UNKNOWN` for a
    /// sample it does not hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceRecord {
    pub stream: ResourceId,
    pub record_id: String,
    /// Exact connector mapping reference for this entity.
    pub mapping_reference: String,
    pub payload: SourceJson,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    pub provenance: SourceRecordProvenance,
    /// What a SQL connector measured about each payload column
    /// (MEDULLA-DECISION-ENGINE-R079.4); empty for every other source.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub column_profiles: BTreeMap<String, column_profile::SqlColumnProfile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SourceIngestionMode {
    Full,
    Delta,
    Reconcile,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceEntityRef {
    pub stream: ResourceId,
    pub record_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
/// A provider-observed edge. EG derives its durable relationship identity from
/// verified tenant/source authority, the exact relation reference and endpoints;
/// the caller cannot supply a competing identity or digest.
pub struct SourceRelationship {
    pub source: SourceEntityRef,
    pub target: SourceEntityRef,
    /// Exact connector relation reference, for example
    /// `connector:demo#relations/Document/contains`.
    pub relation_reference: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub properties: Option<SourceJson>,
    pub provenance: SourceRecordProvenance,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceWithdrawal {
    pub entity: SourceEntityRef,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceCheckpoint {
    pub stream: ResourceId,
    pub position: SourceJson,
    /// Provider-owned content identity for the returned page or snapshot.
    /// EG binds it into checkpoint CAS and replay; it never invents a value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<Digest256>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watermark: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_watermark: Option<String>,
}

impl SourceCheckpoint {
    pub fn digest(&self) -> Result<Digest256, String> {
        Digest256::framed(
            b"eg/source-checkpoint/v1",
            &[
                self.stream.as_str().as_bytes(),
                self.position.canonical_bytes(),
                self.content_hash
                    .as_ref()
                    .map(|digest| digest.as_bytes().as_slice())
                    .unwrap_or(&[]),
                self.watermark.as_deref().unwrap_or_default().as_bytes(),
                self.pending_watermark
                    .as_deref()
                    .unwrap_or_default()
                    .as_bytes(),
            ],
        )
    }
}

pub type SourceRecords = BoundedVec<SourceRecord, MAX_SOURCE_RECORDS>;
pub type SourceRelationships = BoundedVec<SourceRelationship, MAX_SOURCE_RELATIONSHIPS>;
pub type SourceWithdrawals = BoundedVec<SourceWithdrawal, MAX_SOURCE_WITHDRAWALS>;
pub type AuthoritativeLiveIds = BoundedVec<SourceEntityRef, MAX_AUTHORITATIVE_LIVE_IDS>;
pub type SourceFeatures = BoundedVec<SourceFeature, MAX_SOURCE_FEATURES>;

/// One feature a batch derives from its records (MEDULLA-MEDIA-VOCAB-R001.100.2): the fields of
/// the change envelope's `FeatureRecord` minus `operation`. `kind` is `media_tag` today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceFeature {
    pub feature_id: String,
    pub object_id: String,
    pub kind: String,
    #[cfg_attr(feature = "contract-schema", schemars(with = "Vec<u8>"))]
    #[serde(with = "serde_bytes")]
    pub value_msgpack: Vec<u8>,
    pub model_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceIngestionBatch {
    pub connector: ResourceId,
    pub mode: SourceIngestionMode,
    /// Reject source payload/property keys not selected by their manifest map.
    pub strict_schema: bool,
    pub records: SourceRecords,
    #[serde(default)]
    pub relationships: SourceRelationships,
    pub provider_checkpoint: SourceCheckpoint,
    /// `None` is valid only when no cursor has ever committed for this source.
    /// Otherwise the authoritative transaction compares this exact digest with
    /// the stored cursor and rejects stale/concurrent pages.
    pub expected_previous_checkpoint: Option<SourceCheckpoint>,
    /// Required only for `reconcile`. EG compares it with its prior durable
    /// live-set marker and derives tombstones; callers never submit that diff.
    pub authoritative_live_ids: Option<AuthoritativeLiveIds>,
    /// Required with an empty authoritative live set. The verified request must
    /// also carry the dedicated empty-reconciliation capability.
    pub empty_authoritative_approval: Option<String>,
    /// Provider-declared tombstones are accepted only for `delta`.
    #[serde(default)]
    pub withdrawals: SourceWithdrawals,
    /// Batch kind (MEDULLA-INGEST-WORKER-R902.3.1); `Records` by default.
    #[serde(default)]
    pub kind: batch_kind::SourceBatchKind,
    /// The payload of every non-record kind; absent for `Records`.
    #[serde(default)]
    pub extension: Option<batch_kind::SourceBatchExtension>,
    /// Features derived from the records (MEDULLA-MEDIA-VOCAB-R001.100.2). Absent or empty
    /// serializes to the same canonical bytes as a batch without the field.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub features: SourceFeatures,
    /// The chunk node every fact of a `facts` batch was read from
    /// (MEDULLA-UNIFIED-DATA-PLANE-R651.7.7). Valid only on a `facts` batch; absent
    /// serializes to the same canonical bytes as a batch without the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_chunk: Option<String>,
    /// What a refused record does to the rest of the batch (MEDULLA-INGEST-WORKER-R900.7).
    /// The default serializes to the same canonical bytes as a batch without the field.
    #[serde(default, skip_serializing_if = "OnRefusedRecord::is_default")]
    pub on_refused_record: OnRefusedRecord,
}

/// What a batch does when one of its records is refused (MEDULLA-INGEST-WORKER-R900.7).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum OnRefusedRecord {
    /// The other records commit, and the receipt lists each refused one.
    #[default]
    ListIt,
    /// The whole batch is refused with the record's refusal and writes nothing: for a caller
    /// that writes a record and waits for it.
    RefuseBatch,
}

impl OnRefusedRecord {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A request whose structural invariants and byte bound were checked during
/// construction/deserialization.  Tenant, auth, mapping existence and the
/// persisted cursor are deliberately server-side authority checks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceIngestionRequest(SourceIngestionBatch);

impl SourceIngestionRequest {
    pub fn new(batch: SourceIngestionBatch) -> Result<Self, String> {
        validate_batch(&batch)?;
        let request = Self(batch);
        request.canonical_bytes()?;
        Ok(request)
    }

    pub fn as_batch(&self) -> &SourceIngestionBatch {
        &self.0
    }

    pub fn canonical_bytes(&self) -> Result<Vec<u8>, String> {
        let mut buffer = BoundedWriter::new(
            MAX_MUTATION_ENVELOPE_BYTES,
            "source ingestion byte limit exceeded",
        );
        let mut serializer = rmp_serde::Serializer::new(&mut buffer).with_struct_map();
        self.0
            .serialize(&mut serializer)
            .map_err(|_| "source ingestion batch exceeds the mutation envelope byte limit")?;
        Ok(buffer.into_bytes())
    }

    pub fn batch_digest(&self) -> Result<Digest256, String> {
        Digest256::framed(
            SOURCE_INGESTION_DIGEST_DOMAIN.as_bytes(),
            &[&self.canonical_bytes()?],
        )
    }
}

impl<'de> Deserialize<'de> for SourceIngestionRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(SourceIngestionBatch::deserialize(deserializer)?)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SourceIngestionDisposition {
    Committed,
    /// Committed without the records the receipt lists as refused
    /// (MEDULLA-INGEST-WORKER-R900.7).
    CommittedWithRefusals,
    Replayed,
}

/// One raw artifact admitted to content-addressed storage and bound to its
/// source identity. `deduplicated` reports an earlier identical artifact in
/// this batch (stable across replay); the CAS may also reuse bytes admitted by
/// prior batches. Every record retains its own durable provenance binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RawAdmissionReceipt {
    pub stream: ResourceId,
    pub record_id: String,
    pub raw_digest: Digest256,
    pub deduplicated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RawRelationshipAdmissionReceipt {
    pub relationship_id: String,
    pub raw_digest: Digest256,
    pub deduplicated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceMappingReceipt {
    pub kind: SourceMappingKind,
    pub mapping_reference: String,
    pub mapping_digest: Digest256,
    /// A receipt stored by 3.3.5 holds the digest of the whole pack here. A replay answers it
    /// unchanged: it equals no content digest, so the difference shows.
    #[serde(alias = "connector_pack_digest")]
    pub connector_pack_content_digest: Digest256,
    pub catalog: medulla_catalog_types::connector_pack::McpCatalogSnapshotBinding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SourceMappingKind {
    Entity,
    Relationship,
}

/// One root of the ingestion-adjacent capabilities migrating out of their
/// legacy modules into EG under MEDULLA-REPO-INGEST-R003. Each variant names a
/// root that MEDULLA-REPO-INGEST-R003.1..R003.11 claims individually; EG becomes
/// the sole typed home for a root only once it is claimed here and the
/// retiring legacy module stops performing the same computation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum MigratedIngestionCapabilityRoot {
    /// MEDULLA-REPO-INGEST-R003.1 (excludes drift detection).
    StandardizationProcessing,
    /// MEDULLA-REPO-INGEST-R003.2
    InfrastructureProcessing,
    /// MEDULLA-REPO-INGEST-R003.3
    QuantumProcessing,
    /// MEDULLA-REPO-INGEST-R003.4
    SecurityProcessing,
    /// MEDULLA-REPO-INGEST-R003.5
    EnterpriseProtocolHandling,
    /// MEDULLA-REPO-INGEST-R003.6
    EcosystemConceptExtraction,
    /// MEDULLA-REPO-INGEST-R003.7
    TraceOntologyObservability,
    /// MEDULLA-REPO-INGEST-R003.8
    SelfIngestionObservability,
    /// MEDULLA-REPO-INGEST-R003.9
    AuditLoggingObservability,
    /// MEDULLA-REPO-INGEST-R003.10
    RelationalAuthorityGovernance,
    /// MEDULLA-REPO-INGEST-R003.11
    PlacementMiningResearch,
}

impl MigratedIngestionCapabilityRoot {
    /// Claims this root as EG's sole typed home. Refused when the root is
    /// already present in `already_claimed`, so a duplicate writer for the
    /// same migrated root can never be admitted alongside EG's own.
    pub fn claim(self, already_claimed: &[Self]) -> Result<(), String> {
        if already_claimed.contains(&self) {
            return Err(format!(
                "{self:?} is already claimed as EG's sole typed home; refusing a duplicate writer for the same migrated root"
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceTombstoneReceipt {
    pub entity: SourceEntityRef,
    pub node_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceRelationshipTombstoneReceipt {
    pub relationship_id: String,
    pub source: SourceEntityRef,
    pub target: SourceEntityRef,
    pub reason: String,
}

/// Terminal receipt returned only after canonical mutation, raw references,
/// provenance and cursor state have committed.  Its stable `receipt_digest`
/// is the replay currency for the same batch digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceIngestionReceipt {
    pub receipt_id: String,
    pub disposition: SourceIngestionDisposition,
    pub mode: SourceIngestionMode,
    pub batch_digest: Digest256,
    pub mappings: BoundedVec<SourceMappingReceipt, MAX_SOURCE_MAPPING_RECEIPTS>,
    pub raw_admissions: BoundedVec<RawAdmissionReceipt, MAX_SOURCE_RECORDS>,
    pub relationship_raw_admissions:
        BoundedVec<RawRelationshipAdmissionReceipt, MAX_SOURCE_RELATIONSHIPS>,
    pub tombstones: BoundedVec<SourceTombstoneReceipt, MAX_AUTHORITATIVE_LIVE_IDS>,
    pub relationship_tombstones:
        BoundedVec<SourceRelationshipTombstoneReceipt, MAX_SOURCE_RELATIONSHIPS>,
    pub accepted_checkpoint: SourceCheckpoint,
    pub accepted_checkpoint_digest: Digest256,
    pub content_hash: Option<Digest256>,
    pub live_set_digest: Option<Digest256>,
    pub relationship_live_set_digest: Option<Digest256>,
    pub affected_count: u64,
    pub relationship_count: u64,
    pub tombstoned_count: u64,
    pub relationship_tombstoned_count: u64,
    /// Governed, refused and marked record counts of this batch
    /// (MEDULLA-INGEST-WORKER-R900.5).
    pub governance: GovernanceReport,
    /// Stored, superseded and refused row-version evidence of this batch
    /// (MEDULLA-INGEST-WORKER-R901.5).
    #[serde(default)]
    pub row_versions: medulla_ingestion_types::source_governance::RowVersionReport,
    /// Near-duplicate documents linked instead of stored again
    /// (MEDULLA-INGEST-WORKER-R702.4). Observation evidence: not part of the receipt digest.
    #[serde(default)]
    pub documents: crate::source_document::DocumentReport,
    /// The visual units the batch's documents list for the worker, at most
    /// [`crate::source_document::MAX_RECEIPT_VISUAL_UNITS`] in all (MEDULLA-INGEST-WORKER-R922.3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub visual: Vec<crate::source_document::DocumentVisualUnits>,
    /// Papers refused by their identity, receipt or provenance checks
    /// (MEDULLA-MEDIA-VOCAB-R002.5.5). Observation evidence: not part of the receipt digest.
    #[serde(default)]
    pub papers: medulla_types_contract::paper_ingest::PaperReport,
    /// Every record the batch refused, with its reason (MEDULLA-INGEST-WORKER-R900.7).
    /// Observation evidence: not part of the receipt digest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused_records: Vec<medulla_ingestion_types::source_governance::RefusedSourceRecord>,
    /// Per-unit outcomes, counts and links of a `facts` batch
    /// (MEDULLA-INGEST-WORKER-R701.5, R701.7); empty for every other kind. Observation
    /// evidence: not part of the receipt digest.
    #[serde(default)]
    pub facts: medulla_ingestion_types::extracted_fact::FactReport,
    /// Updated, refused and stale counts of an `access` batch
    /// (MEDULLA-INGEST-WORKER-R902.5); absent for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<AccessReport>,
    /// Evidence of an `enumeration` batch (MEDULLA-INGEST-WORKER-R903.5); absent for
    /// every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconcile: Option<ReconcileReport>,
    /// Containers upserted and edges written and removed by a `containers` batch
    /// (MEDULLA-INGEST-WORKER-R904.5); absent for every other kind. Observation evidence: not
    /// part of the receipt digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub containers: Option<medulla_ingestion_types::source_governance::ContainerReport>,
    /// The thread, message and concept-link counts of a `transcripts` batch
    /// (MEDULLA-INGEST-WORKER-R003.17); absent for every other kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<crate::source_transcript::TranscriptReceipt>,
    /// Written, unchanged and refused counts of this batch
    /// (MEDULLA-INGEST-WORKER-R606.1).
    pub report: IngestBatchReport,
    /// The same counts per ontology class, at most 1,024 entries.
    pub classes: BoundedVec<ClassReport, MAX_CLASS_REPORTS>,
    pub committed_graph_version: u64,
    /// One drift report per stream of the batch whose `approved:<stream>`
    /// contract is in force (MEDULLA-TYPED-PACKS-R714). Observation evidence:
    /// not part of the receipt digest, empty on a replay and when no stream
    /// has an approved contract.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drift: Vec<StreamDrift>,
    /// Every SQL column whose values stayed out of the embedding set, with
    /// its reason (MEDULLA-DECISION-ENGINE-R079.4). Replayed from the
    /// committed receipt; not part of the receipt digest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub column_exclusions: Vec<column_profile::ColumnExclusion>,
    /// Every column value that entered the embedding set
    /// (MEDULLA-DECISION-ENGINE-R079.6). Replayed; not part of the digest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embedding_set: Vec<column_profile::EmbeddingSetEntry>,
    /// The stream's content-version object id (the live-set marker id): every
    /// batch to one stream advances this one object.
    pub stream_object_id: String,
    /// The batch digest of the prior batch on the stream, `None` for its first.
    pub previous_content_digest: Option<Digest256>,
    pub receipt_digest: Digest256,
}

/// The drift of one stream's delivery against its approved contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StreamDrift {
    pub stream: ResourceId,
    pub report: medulla_catalog_types::graph_schema::drift::DriftReport,
}

/// Read-only restart/failover key. Tenant and graph remain verified server
/// authority and therefore never appear in this caller payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceIngestStatusRequest {
    pub connector: ResourceId,
    pub stream: ResourceId,
}

/// Latest checkpoint accepted by the one EG ingestion authority for a source
/// partition. `None` means no batch has committed; callers must not substitute
/// a local checkpoint in that case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SourceIngestStatus {
    pub connector: ResourceId,
    pub stream: ResourceId,
    pub accepted_checkpoint: Option<SourceCheckpoint>,
    pub accepted_checkpoint_digest: Option<Digest256>,
    pub content_hash: Option<Digest256>,
    pub live_set_digest: Option<Digest256>,
    pub relationship_live_set_digest: Option<Digest256>,
    pub last_batch_digest: Option<Digest256>,
    pub last_receipt_id: Option<String>,
    pub committed_graph_version: Option<u64>,
}

fn validate_batch(batch: &SourceIngestionBatch) -> Result<(), String> {
    batch_kind::validate_kind(batch)?;
    validate_cursor_fields(
        &batch.provider_checkpoint,
        "provider checkpoint",
        "checkpoint watermark",
        "checkpoint pending watermark",
    )?;
    validate_previous_checkpoint(batch)?;
    validate_records(batch)?;
    validate_features(batch)?;
    validate_relationships(batch)?;
    validate_reconciliation(batch)?;
    Ok(())
}

fn validate_cursor_fields(
    cursor: &SourceCheckpoint,
    cursor_field: &str,
    watermark_field: &str,
    pending_watermark_field: &str,
) -> Result<(), String> {
    validate_cursor(cursor, cursor_field)?;
    validate_cursor_text_fields(cursor, watermark_field, pending_watermark_field)
}

fn validate_cursor_text_fields(
    cursor: &SourceCheckpoint,
    watermark_field: &str,
    pending_watermark_field: &str,
) -> Result<(), String> {
    validate_text(cursor.watermark.as_deref(), watermark_field)?;
    validate_text(cursor.pending_watermark.as_deref(), pending_watermark_field)
}

fn validate_previous_checkpoint(batch: &SourceIngestionBatch) -> Result<(), String> {
    let Some(previous) = &batch.expected_previous_checkpoint else {
        return Ok(());
    };
    if previous.stream != batch.provider_checkpoint.stream {
        return Err("previous checkpoint stream must match the submitted checkpoint".into());
    }
    validate_cursor(previous, "previous checkpoint")?;
    if previous.digest()? == batch.provider_checkpoint.digest()? {
        return Err("provider checkpoint must differ from expected_previous_checkpoint".into());
    }
    validate_cursor_text_fields(
        previous,
        "previous cursor watermark",
        "previous cursor pending watermark",
    )?;
    Ok(())
}

/// The feature kind of a media tag (MEDULLA-MEDIA-VOCAB-R001.100.2).
pub const MEDIA_TAG_FEATURE_KIND: &str = "media_tag";
/// The feature kind of a media derivation, a transcript or caption
/// (MEDULLA-MEDIA-VOCAB-R650.3).
pub const MEDIA_DERIVATION_FEATURE_KIND: &str = "media_derivation";

fn validate_features(batch: &SourceIngestionBatch) -> Result<(), String> {
    if batch.features.is_empty() {
        return Ok(());
    }
    if batch.kind != batch_kind::SourceBatchKind::Records {
        return Err("source features are accepted only on a records batch".into());
    }
    let mut ids = BTreeSet::new();
    for feature in &batch.features {
        if feature.feature_id.is_empty()
            || feature.object_id.is_empty()
            || feature.model_version.is_empty()
        {
            return Err("source feature ids and model version must be non-empty".into());
        }
        if feature.kind != MEDIA_TAG_FEATURE_KIND && feature.kind != MEDIA_DERIVATION_FEATURE_KIND {
            return Err("source feature kind is not supported".into());
        }
        if !ids.insert(feature.feature_id.as_str()) {
            return Err(format!("duplicate source feature {}", feature.feature_id));
        }
    }
    Ok(())
}

fn validate_records(batch: &SourceIngestionBatch) -> Result<(), String> {
    let mut identities = BTreeSet::new();
    for record in &batch.records {
        validate_record(record, batch, &mut identities)?;
    }
    Ok(())
}

fn validate_record(
    record: &SourceRecord,
    batch: &SourceIngestionBatch,
    identities: &mut BTreeSet<(String, String)>,
) -> Result<(), String> {
    if record.stream != batch.provider_checkpoint.stream {
        return Err("every source record stream must match the provider checkpoint".into());
    }
    // A record whose provenance connector differs from the batch's is NOT refused
    // here: MEDULLA-INGEST-WORKER-R606.4 puts that refusal in `prepare`
    // (`require_provenance` answers MATERIALIZE_NO_PROVENANCE before any mapping is
    // resolved). Refusing it at decode would hide the spec's code behind a wire
    // decode error.
    validate_required_text(&record.record_id, "source record id")?;
    validate_mapping_reference(&record.mapping_reference)?;
    validate_text(record.updated_at.as_deref(), "source updated_at")?;
    validate_required_text(&record.provenance.server, "provenance server")?;
    validate_required_text(&record.provenance.tool, "provenance tool")?;
    validate_required_text(&record.provenance.source_uri, "provenance source_uri")?;
    let payload = record.payload.value()?;
    if !payload.is_object() {
        return Err("source record payload must be a JSON object".into());
    }
    for (column, profile) in &record.column_profiles {
        profile.validate(column)?;
        if payload.get(column).is_none() {
            return Err(format!(
                "{}: column `{column}` has a profile but no payload value",
                medulla_types_contract::contract::ServerErrorCode::SourceColumnProfileInvalid
                    .as_str()
            ));
        }
    }
    if !identities.insert((record.stream.as_str().to_owned(), record.record_id.clone())) {
        return Err("source ingestion batch contains a duplicate source identity".into());
    }
    Ok(())
}

fn validate_relationships(batch: &SourceIngestionBatch) -> Result<(), String> {
    let mut identities = BTreeSet::new();
    for relationship in &batch.relationships {
        validate_mapping_reference(&relationship.relation_reference)?;
        // A relationship endpoint may name a record of another stream of the connector (an
        // observation links to the machine of the machines stream): the relation reference binds
        // each endpoint's resource type and prepare resolves the endpoint against the batch or
        // the stored graph. Only its record id is checked here.
        validate_required_text(&relationship.source.record_id, "source entity record id")?;
        validate_required_text(&relationship.target.record_id, "source entity record id")?;
        if relationship.source == relationship.target {
            return Err("source relationship endpoints must differ".into());
        }
        if relationship.provenance.connector != batch.connector {
            return Err(
                "source relationship provenance connector must match the batch connector".into(),
            );
        }
        validate_required_text(
            &relationship.provenance.server,
            "relationship provenance server",
        )?;
        validate_required_text(
            &relationship.provenance.tool,
            "relationship provenance tool",
        )?;
        validate_required_text(
            &relationship.provenance.source_uri,
            "relationship provenance source_uri",
        )?;
        if relationship
            .properties
            .as_ref()
            .is_some_and(|properties| !properties.value().is_ok_and(|value| value.is_object()))
        {
            return Err("source relationship properties must be a JSON object".into());
        }
        if !identities.insert((
            &relationship.source,
            &relationship.target,
            relationship.relation_reference.as_str(),
        )) {
            return Err("source ingestion batch contains duplicate relationship identity".into());
        }
    }
    Ok(())
}

fn validate_reconciliation(batch: &SourceIngestionBatch) -> Result<(), String> {
    validate_mode_contract(batch)?;
    let live = validated_live_ids(batch)?;
    let withdrawals = validated_withdrawals(batch, &live)?;
    validate_reconciliation_membership(batch, &live, &withdrawals)
}

fn validate_mode_contract(batch: &SourceIngestionBatch) -> Result<(), String> {
    match batch.mode {
        SourceIngestionMode::Full => validate_full_mode(batch),
        SourceIngestionMode::Delta => validate_delta_mode(batch),
        SourceIngestionMode::Reconcile => validate_reconcile_mode(batch),
    }
}

fn validate_full_mode(batch: &SourceIngestionBatch) -> Result<(), String> {
    if batch.authoritative_live_ids.is_some() || !batch.withdrawals.is_empty() {
        return Err(
            "full ingestion is non-authoritative and cannot declare reconciliation state".into(),
        );
    }
    let empty = batch.records.is_empty() && batch.relationships.is_empty();
    match (empty, batch.empty_authoritative_approval.as_deref()) {
        (true, Some(approval)) => validate_required_text(approval, "empty authoritative approval"),
        (true, None) => {
            Err("empty full ingestion requires a governed authoritative-empty approval".into())
        }
        (false, Some(_)) => {
            Err("empty authoritative approval is valid only for an empty full snapshot".into())
        }
        (false, None) => Ok(()),
    }
}

fn validate_delta_mode(batch: &SourceIngestionBatch) -> Result<(), String> {
    if batch.authoritative_live_ids.is_some() || batch.empty_authoritative_approval.is_some() {
        Err("delta ingestion cannot declare an authoritative live set".into())
    } else {
        Ok(())
    }
}

fn validate_reconcile_mode(batch: &SourceIngestionBatch) -> Result<(), String> {
    if !batch.withdrawals.is_empty() {
        return Err("reconcile ingestion derives tombstones and forbids caller withdrawals".into());
    }
    // An enumeration page rides mode reconcile (MEDULLA-INGEST-WORKER-R903.3): the
    // page's ids are the authoritative live ids of the run, carried by the page
    // extension, while R902.3.1 keeps the top-level field empty for every
    // non-record kind. The page extension is validated on its own.
    if batch.kind == batch_kind::SourceBatchKind::Enumeration {
        return Ok(());
    }
    let live = batch
        .authoritative_live_ids
        .as_ref()
        .ok_or_else(|| "reconcile ingestion requires authoritative_live_ids".to_string())?;
    match (
        live.is_empty(),
        batch.empty_authoritative_approval.as_deref(),
    ) {
        (true, Some(approval)) => validate_required_text(approval, "empty authoritative approval"),
        (true, None) => {
            Err("empty authoritative reconciliation requires a governed approval".into())
        }
        (false, Some(_)) => {
            Err("empty authoritative approval is valid only for an empty live set".into())
        }
        (false, None) => Ok(()),
    }
}

fn validated_live_ids(batch: &SourceIngestionBatch) -> Result<BTreeSet<SourceEntityRef>, String> {
    let mut live = BTreeSet::new();
    for entity in batch.authoritative_live_ids.iter().flatten() {
        validate_entity_ref(entity, &batch.provider_checkpoint.stream)?;
        if !live.insert(entity.clone()) {
            return Err("authoritative live ids must be unique".into());
        }
    }
    Ok(live)
}

fn validated_withdrawals(
    batch: &SourceIngestionBatch,
    live: &BTreeSet<SourceEntityRef>,
) -> Result<BTreeSet<SourceEntityRef>, String> {
    let mut withdrawals = BTreeSet::new();
    for withdrawal in &batch.withdrawals {
        validate_entity_ref(&withdrawal.entity, &batch.provider_checkpoint.stream)?;
        validate_required_text(&withdrawal.reason, "source withdrawal reason")?;
        if !withdrawals.insert(withdrawal.entity.clone()) {
            return Err("source withdrawals must be unique".into());
        }
        if live.contains(&withdrawal.entity) {
            return Err("a source entity cannot be both live and withdrawn".into());
        }
    }
    Ok(withdrawals)
}

fn validate_reconciliation_membership(
    batch: &SourceIngestionBatch,
    live: &BTreeSet<SourceEntityRef>,
    withdrawals: &BTreeSet<SourceEntityRef>,
) -> Result<(), String> {
    let observed: BTreeSet<_> = batch
        .records
        .iter()
        .map(|record| SourceEntityRef {
            stream: record.stream.clone(),
            record_id: record.record_id.clone(),
        })
        .collect();
    if observed.iter().any(|entity| withdrawals.contains(entity)) {
        return Err("a source entity cannot be both observed and withdrawn".into());
    }
    if batch.relationships.iter().any(|relationship| {
        withdrawals.contains(&relationship.source) || withdrawals.contains(&relationship.target)
    }) {
        return Err("a source relationship cannot reference a withdrawn entity".into());
    }
    if batch.mode == SourceIngestionMode::Reconcile {
        if observed.iter().any(|entity| !live.contains(entity)) {
            return Err("every reconciled source record must be in authoritative_live_ids".into());
        }
        if batch.relationships.iter().any(|relationship| {
            !live.contains(&relationship.source) || !live.contains(&relationship.target)
        }) {
            return Err("reconciled relationship endpoints must be authoritative live ids".into());
        }
    }
    Ok(())
}

fn validate_entity_ref(entity: &SourceEntityRef, stream: &ResourceId) -> Result<(), String> {
    if &entity.stream != stream {
        return Err("source entity stream must match the provider checkpoint".into());
    }
    validate_required_text(&entity.record_id, "source entity record id")
}

fn validate_mapping_reference(reference: &str) -> Result<(), String> {
    if reference.is_empty() || reference.len() > MAX_MAPPING_REFERENCE_BYTES {
        return Err("source ingestion requires bounded mapping references".into());
    }
    Ok(())
}

fn validate_cursor(cursor: &SourceCheckpoint, field: &str) -> Result<(), String> {
    cursor
        .position
        .value()
        .map(|_| ())
        .map_err(|error| format!("{field} position is invalid: {error}"))
}

fn validate_json_depth(value: &serde_json::Value, depth: usize) -> Result<(), String> {
    if depth > medulla_types::msgpack::DEFAULT_MAX_DEPTH {
        return Err("source JSON nesting limit exceeded".into());
    }
    match value {
        serde_json::Value::Array(values) => {
            for value in values {
                validate_json_depth(value, depth + 1)?;
            }
        }
        serde_json::Value::Object(values) => {
            for value in values.values() {
                validate_json_depth(value, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn canonical_json(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Array(values) => {
            serde_json::Value::Array(values.into_iter().map(canonical_json).collect())
        }
        serde_json::Value::Object(values) => {
            let sorted: std::collections::BTreeMap<_, _> = values.into_iter().collect();
            serde_json::Value::Object(
                sorted
                    .into_iter()
                    .map(|(key, value)| (key, canonical_json(value)))
                    .collect(),
            )
        }
        other => other,
    }
}

fn validate_required_text(value: &str, field: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err(format!("{field} must not be empty"));
    }
    validate_text(Some(value), field)
}

fn validate_text(value: Option<&str>, field: &str) -> Result<(), String> {
    if let Some(value) = value {
        if value.is_empty() {
            return Err(format!("{field} must not be empty when present"));
        }
        if value.len() > MAX_SOURCE_TEXT_BYTES {
            return Err(format!("{field} exceeds {MAX_SOURCE_TEXT_BYTES} bytes"));
        }
    }
    Ok(())
}
