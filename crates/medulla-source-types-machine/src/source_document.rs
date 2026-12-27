//! Normalized documents and their terminal source-ingestion outcomes
//! (MEDULLA-INGEST-WORKER-R003.7).
//!
//! A normalized document names the source record it was read from inside a
//! validated [`SourceIngestionRequest`]; tenant and policy identity are never
//! part of these records, because the server derives them from verified
//! authority. The validator, quarantine commit and replay are later rows
//! (R003.8 to R003.12).

use serde::{Deserialize, Serialize};

use crate::source_ingestion::{
    SourceCheckpoint, SourceEntityRef, SourceIngestionReceipt, SourceIngestionRequest,
};
use medulla_types_contract::contract::Digest256;

/// Maximum atom or concept references one normalized document may name.
pub const MAX_DOCUMENT_REFS: usize = 4_096;

/// One source record normalized into a document with atom and concept ids.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct NormalizedDocument {
    pub document_id: String,
    pub source: SourceEntityRef,
    pub source_digest: Digest256,
    pub mapping_revision: String,
    pub atom_ids: Vec<String>,
    #[serde(default)]
    pub concept_ids: Vec<String>,
}

/// What kind of image a visual unit is (MEDULLA-INGEST-WORKER-R922.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum VisualKind {
    /// A page with no text and at least one image.
    ImageOnlyPage,
    /// A picture inside a page or a section.
    Figure,
    /// A table that is an image.
    TableImage,
}

/// The region of a page an image covers: the `PageRegion` evidence address, in the
/// page's own units.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct VisualRegion {
    pub page: u32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

// Readers build a region from finite matrix products only, so equality is total.
impl Eq for VisualRegion {}

/// An image a reader found and could not read as text: the SDK worker runs OCR or a
/// vision model on it and sends the text back as a derived fragment
/// (MEDULLA-INGEST-WORKER-R922.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct VisualUnit {
    /// `<first 16 hex of the file SHA-256>:<page or 0>:<ordinal>`, see [`visual_unit_id`].
    pub unit_id: String,
    /// The 1-based page, when the source is paged.
    #[serde(default)]
    pub page: Option<u32>,
    pub kind: VisualKind,
    /// The page region the image covers.
    #[serde(default)]
    pub region: Option<VisualRegion>,
    /// The caption or alt text of the image.
    #[serde(default)]
    pub caption: Option<String>,
    /// The package part that holds the image bytes, such as `word/media/image1.png`.
    #[serde(default)]
    pub media_part: Option<String>,
}

/// The id of the visual unit at `ordinal` of the file with digest `file`, on `page`
/// (0 when the source is unpaged).
pub fn visual_unit_id(file: Digest256, page: Option<u32>, ordinal: u32) -> String {
    format!("{}:{}:{ordinal}", &file.to_hex()[..16], page.unwrap_or(0))
}

/// The visual units one committed document lists for the worker, with the digest of the file
/// they were read from (MEDULLA-INGEST-WORKER-R922.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DocumentVisualUnits {
    pub document_id: String,
    pub file_sha256: String,
    pub units: Vec<VisualUnit>,
}

/// Most visual units one receipt lists; the full list reads through `GetNode`.
pub const MAX_RECEIPT_VISUAL_UNITS: usize = 1_024;

/// Per-batch document counts of a `SourceIngest` receipt.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DocumentReport {
    /// Documents linked to an earlier near duplicate instead of stored again
    /// (MEDULLA-INGEST-WORKER-R702.4). A link is not a refusal and has no error code.
    #[serde(default)]
    pub duplicates: u64,
    /// Atoms stored from documents whose dedup outcome is `Original`: the atoms
    /// `atom_methods` writes (MEDULLA-INGEST-WORKER-R003.5).
    #[serde(default)]
    pub atoms_emitted: u64,
    /// Atoms of near-duplicate documents: linked to the original, not stored
    /// (MEDULLA-INGEST-WORKER-R003.5). An atom without a provenance key is not
    /// counted: it quarantines the whole batch (R003.10).
    #[serde(default)]
    pub atoms_refused: u64,
    /// Atoms of derived text (OCR or vision), never counted in `atoms_emitted`
    /// (MEDULLA-INGEST-WORKER-R922.5).
    #[serde(default)]
    pub atoms_derived: u64,
    /// Chunks of stored documents by kind (MEDULLA-INGEST-WORKER-R920.6).
    #[serde(default)]
    pub chunks_prose: u64,
    #[serde(default)]
    pub chunks_list: u64,
    #[serde(default)]
    pub chunks_table: u64,
    #[serde(default)]
    pub chunks_figure: u64,
    #[serde(default)]
    pub chunks_code: u64,
    /// Units longer than the chunk window kept whole (MEDULLA-INGEST-WORKER-R920.6).
    #[serde(default)]
    pub oversize_units: u64,
}

/// Why a normalized document does not fit the request it claims to come from.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NormalizedDocumentShapeError {
    #[error("{0} must not be blank")]
    Blank(&'static str),
    #[error("{0} holds more than {MAX_DOCUMENT_REFS} entries")]
    TooMany(&'static str),
    #[error("normalized document names a record absent from the source request")]
    UnknownSourceRecord,
}

impl NormalizedDocument {
    /// Check the document's own shape and that it names a record of `request`.
    pub fn validate_against(
        &self,
        request: &SourceIngestionRequest,
    ) -> Result<(), NormalizedDocumentShapeError> {
        if self.document_id.trim().is_empty() {
            return Err(NormalizedDocumentShapeError::Blank("document_id"));
        }
        if self.mapping_revision.trim().is_empty() {
            return Err(NormalizedDocumentShapeError::Blank("mapping_revision"));
        }
        for (field, refs) in [
            ("atom_ids", &self.atom_ids),
            ("concept_ids", &self.concept_ids),
        ] {
            if refs.len() > MAX_DOCUMENT_REFS {
                return Err(NormalizedDocumentShapeError::TooMany(field));
            }
            if refs.iter().any(|id| id.trim().is_empty()) {
                return Err(NormalizedDocumentShapeError::Blank(field));
            }
        }
        let known = request.as_batch().records.as_slice().iter().any(|record| {
            record.stream == self.source.stream && record.record_id == self.source.record_id
        });
        if !known {
            return Err(NormalizedDocumentShapeError::UnknownSourceRecord);
        }
        Ok(())
    }
}

/// Evidence that a document was normalized and accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct NormalizationReceipt {
    pub document_id: String,
    pub source_digest: Digest256,
    pub mapping_revision: String,
    pub atom_ids: Vec<String>,
    #[serde(default)]
    pub concept_ids: Vec<String>,
}

/// Why a batch was quarantined instead of accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum QuarantineReason {
    NormalizationFailed,
    MissingProvenance,
    MappingRevisionMismatch,
    /// The delivery breaks an approved contract under the quarantine policy
    /// (MEDULLA-TYPED-PACKS-R715).
    SchemaDrift,
}

/// Why one document of a batch fails ingestion (MEDULLA-INGEST-WORKER-R003.10). Each
/// variant maps to exactly one [`QuarantineReason`] and one rule id; the batch is
/// quarantined, never errored past commit.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DocumentIngestError {
    /// `complete_document` failed: no text, no atom, or a record that does not normalize.
    #[error("DOCUMENT_NORMALIZATION_FAILED: {0}")]
    NormalizationFailed(String),
    /// An atom without a provenance key. Not `MATERIALIZE_NO_PROVENANCE`, which is a
    /// batch without a source system.
    #[error("ATOM_PROVENANCE_MISSING: {0}")]
    MissingProvenance(String),
    /// The mapping a record names is not the revision the batch resolved.
    #[error("MAPPING_REVISION_MISMATCH: {0}")]
    MappingRevisionMismatch(String),
    /// A reader refused the file (MEDULLA-INGEST-WORKER-R700.4). The text is
    /// `<code>: <detail>` with `code` one of [`READER_REFUSAL_CODES`]; the code is the rule id.
    #[error("{0}")]
    ReaderRefused(String),
    /// A stream of the delivery breaks its approved contract and the policy is quarantine
    /// (MEDULLA-TYPED-PACKS-R715). The text names the report digests, never a record.
    #[error("SCHEMA_DRIFT_QUARANTINED: {0}")]
    SchemaDrift(String),
}

/// The closed reader refusal codes of MEDULLA-INGEST-WORKER-R700.4 and the splitter refusal
/// codes of MEDULLA-INGEST-WORKER-R920.5. Each is the rule id of the quarantine it causes, with
/// reason `NormalizationFailed`.
pub const READER_REFUSAL_CODES: [&str; 6] = [
    "READER_TOO_LARGE",
    "READER_ENCRYPTED",
    "READER_UNSUPPORTED_MEDIA_TYPE",
    "READER_CORRUPT",
    "CHUNK_UNIT_TOO_LARGE",
    "CHUNK_CONFIG_INVALID",
];

impl DocumentIngestError {
    /// A reader refusal for `code`, or a plain normalization failure when `code` is not one of
    /// [`READER_REFUSAL_CODES`] (a reader's own construction codes stay normalization failures).
    pub fn from_reader_code(code: &str, detail: &str) -> Self {
        if READER_REFUSAL_CODES.contains(&code) {
            Self::ReaderRefused(format!("{code}: {detail}"))
        } else {
            Self::NormalizationFailed(format!("{code}: {detail}"))
        }
    }
}

impl DocumentIngestError {
    /// The quarantine reason this error maps to.
    pub fn quarantine_reason(&self) -> QuarantineReason {
        match self {
            Self::NormalizationFailed(_) => QuarantineReason::NormalizationFailed,
            Self::MissingProvenance(_) => QuarantineReason::MissingProvenance,
            Self::MappingRevisionMismatch(_) => QuarantineReason::MappingRevisionMismatch,
            Self::ReaderRefused(_) => QuarantineReason::NormalizationFailed,
            Self::SchemaDrift(_) => QuarantineReason::SchemaDrift,
        }
    }

    /// The rule id recorded with the quarantine.
    pub fn rule_id(&self) -> &'static str {
        match self {
            Self::ReaderRefused(text) => READER_REFUSAL_CODES
                .into_iter()
                .find(|code| text.starts_with(code))
                .unwrap_or("DOCUMENT_NORMALIZATION_FAILED"),
            Self::NormalizationFailed(_) => "DOCUMENT_NORMALIZATION_FAILED",
            Self::MissingProvenance(_) => "ATOM_PROVENANCE_MISSING",
            Self::MappingRevisionMismatch(_) => "MAPPING_REVISION_MISMATCH",
            Self::SchemaDrift(_) => "SCHEMA_DRIFT_QUARANTINED",
        }
    }
}

/// Whether a quarantined batch may be replayed after repair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ReplayDisposition {
    Replayable,
    Terminal,
}

/// Durable evidence of a quarantined batch. It never claims an accepted
/// checkpoint: the prior accepted checkpoint is optional and is `None` for the
/// first batch of a stream. The evidence reference is restricted; source text
/// is never carried here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct QuarantineReceipt {
    pub reason: QuarantineReason,
    pub rule_id: String,
    pub source_digest: Digest256,
    pub mapping_revision: String,
    pub restricted_evidence_ref: String,
    pub replay: ReplayDisposition,
    pub prior_accepted_checkpoint: Option<SourceCheckpoint>,
    pub committed_graph_version: u64,
}

/// The stored policy action a quarantine read needs (MEDULLA-INGEST-WORKER-R003.17.1). It is held
/// exactly (or through a wildcard of its domain), independent of tenant membership.
pub const QUARANTINE_READ_ACTION: &str = "source:quarantine:read";

/// The stored evidence of one quarantined batch, read back by `QuarantineRead`: the receipt fields
/// the evidence node holds. Source text is never stored, so it is never returned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct QuarantineEvidence {
    pub restricted_evidence_ref: String,
    pub reason: QuarantineReason,
    pub rule_id: String,
    pub source_digest: Digest256,
    pub mapping_revision: String,
    pub replay: ReplayDisposition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_accepted_checkpoint: Option<SourceCheckpoint>,
}

/// What `QuarantineRead` answers: the evidence, or `None` when the batch has no stored or visible
/// quarantine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct QuarantineReadView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quarantine: Option<QuarantineEvidence>,
}

/// The terminal outcome of one source-ingestion batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", content = "receipt", rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SourceIngestionOutcome {
    Accepted(Box<SourceIngestionReceipt>),
    Quarantined(Box<QuarantineReceipt>),
}

impl SourceIngestionOutcome {
    /// The accepted receipt, or the quarantine receipt when the batch was
    /// quarantined.
    pub fn into_accepted(self) -> Result<SourceIngestionReceipt, Box<QuarantineReceipt>> {
        match self {
            Self::Accepted(receipt) => Ok(*receipt),
            Self::Quarantined(receipt) => Err(receipt),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::source_ingestion::{
        SourceIngestionBatch, SourceIngestionDisposition, SourceIngestionMode, SourceJson,
        SourceRecord, SourceRecordProvenance,
    };
    use medulla_types_contract::{contract::BoundedVec, contract::ResourceId};

    fn digest(byte: u8) -> Digest256 {
        Digest256::from_bytes([byte; 32])
    }

    fn checkpoint(page: u32) -> SourceCheckpoint {
        SourceCheckpoint {
            stream: ResourceId::new("docs").unwrap(),
            position: SourceJson::new(json!({ "page": page })).unwrap(),
            content_hash: None,
            watermark: None,
            pending_watermark: None,
        }
    }

    fn request() -> SourceIngestionRequest {
        SourceIngestionRequest::new(SourceIngestionBatch {
            connector: ResourceId::new("wiki").unwrap(),
            mode: SourceIngestionMode::Delta,
            strict_schema: true,
            records: BoundedVec::new(vec![SourceRecord {
                stream: ResourceId::new("docs").unwrap(),
                record_id: "page-1".into(),
                mapping_reference: "connector:wiki#mappings/page".into(),
                payload: SourceJson::new(json!({"title": "Runbook"})).unwrap(),
                updated_at: None,
                provenance: SourceRecordProvenance {
                    connector: ResourceId::new("wiki").unwrap(),
                    adapter_kind: ResourceId::new("mcp").unwrap(),
                    server: "wiki-server".into(),
                    tool: "list_pages".into(),
                    tool_schema_sha256: digest(1),
                    source_uri: "wiki://docs/page-1".into(),
                },
                column_profiles: Default::default(),
            }])
            .unwrap(),
            relationships: BoundedVec::new(Vec::new()).unwrap(),
            provider_checkpoint: checkpoint(1),
            expected_previous_checkpoint: None,
            authoritative_live_ids: None,
            empty_authoritative_approval: None,
            withdrawals: BoundedVec::new(Vec::new()).unwrap(),
            kind: Default::default(),
            extension: None,
            features: Default::default(),
            source_chunk: None,
            on_refused_record: Default::default(),
        })
        .unwrap()
    }

    fn document() -> NormalizedDocument {
        NormalizedDocument {
            document_id: "doc-1".into(),
            source: SourceEntityRef {
                stream: ResourceId::new("docs").unwrap(),
                record_id: "page-1".into(),
            },
            source_digest: digest(2),
            mapping_revision: "rev-3".into(),
            atom_ids: vec!["atom-1".into(), "atom-2".into()],
            concept_ids: vec!["concept:runbook".into()],
        }
    }

    fn accepted() -> SourceIngestionReceipt {
        SourceIngestionReceipt {
            receipt_id: "source-ingest:abc".into(),
            disposition: SourceIngestionDisposition::Committed,
            mode: SourceIngestionMode::Delta,
            batch_digest: digest(3),
            mappings: BoundedVec::new(Vec::new()).unwrap(),
            raw_admissions: BoundedVec::new(Vec::new()).unwrap(),
            relationship_raw_admissions: BoundedVec::new(Vec::new()).unwrap(),
            tombstones: BoundedVec::new(Vec::new()).unwrap(),
            relationship_tombstones: BoundedVec::new(Vec::new()).unwrap(),
            accepted_checkpoint: checkpoint(1),
            accepted_checkpoint_digest: digest(4),
            content_hash: None,
            live_set_digest: None,
            relationship_live_set_digest: None,
            affected_count: 1,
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
            report: Default::default(),
            classes: BoundedVec::new(Vec::new()).unwrap(),
            committed_graph_version: 9,
            drift: Vec::new(),
            column_exclusions: Vec::new(),
            embedding_set: Vec::new(),
            stream_object_id: "source-live-set:test".into(),
            previous_content_digest: None,
            receipt_digest: digest(5),
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R829.5
    #[test]
    fn a_mapping_stored_by_the_previous_release_reads() {
        use crate::source_ingestion::{SourceMappingKind, SourceMappingReceipt};
        let row = json!({
            "kind": SourceMappingKind::Entity,
            "mapping_reference": "connector:demo#mappings/item",
            "mapping_digest": digest(6),
            "connector_pack_digest": digest(7),
            "catalog": {
                "configuration_revision": 1,
                "catalog_generation": 1,
                "snapshot_digest": digest(8),
                "child_connection_generation": 1,
                "authorization_scope_digest": digest(9),
            },
        });
        let receipt: SourceMappingReceipt = serde_json::from_value(row).unwrap();
        assert_eq!(receipt.connector_pack_content_digest, digest(7));
    }

    // spec: MEDULLA-CONTRACT-R081.5
    /// The form of release 3.3.5 names the pack digest only when the current pack has the content
    /// the batch was mapped with; without a current pack the content digest stays.
    #[test]
    fn a_receipt_without_a_current_pack_keeps_the_content_digest() {
        use crate::source_ingestion::previous_release::{CurrentPack, ReceiptForm335};
        use crate::source_ingestion::{SourceMappingKind, SourceMappingReceipt};
        use medulla_catalog_types::connector_pack::McpCatalogSnapshotBinding;

        let mut receipt = accepted();
        receipt.mappings = BoundedVec::new(vec![SourceMappingReceipt {
            kind: SourceMappingKind::Entity,
            mapping_reference: "connector:demo#mappings/item".into(),
            mapping_digest: digest(6),
            connector_pack_content_digest: digest(7),
            catalog: McpCatalogSnapshotBinding {
                configuration_revision: 1,
                catalog_generation: 1,
                snapshot_digest: digest(8),
                child_connection_generation: 1,
                authorization_scope_digest: digest(9),
            },
        }])
        .unwrap();
        let current = |content| {
            Some(CurrentPack {
                content_digest: digest(content),
                pack_digest: digest(10),
            })
        };
        for (pack, expected) in [(None, 7), (current(7), 10), (current(11), 7)] {
            let form = serde_json::to_value(ReceiptForm335::new(&receipt, pack)).unwrap();
            assert_eq!(
                form["mappings"][0]["connector_pack_digest"],
                json!(digest(expected))
            );
        }
    }

    // spec: MEDULLA-INGEST-WORKER-R003.7
    #[test]
    fn document_receipt_round_trips() {
        let request = request();
        let doc = document();
        assert_eq!(doc.validate_against(&request), Ok(()));
        let encoded = serde_json::to_value(&doc).unwrap();
        assert_eq!(
            serde_json::from_value::<NormalizedDocument>(encoded.clone()).unwrap(),
            doc
        );

        // Tenant and policy come from verified authority, never the payload.
        let mut spoofed = encoded;
        spoofed["tenant"] = json!("other-tenant");
        assert!(serde_json::from_value::<NormalizedDocument>(spoofed).is_err());

        let foreign = NormalizedDocument {
            source: SourceEntityRef {
                stream: ResourceId::new("docs").unwrap(),
                record_id: "page-404".into(),
            },
            ..document()
        };
        assert_eq!(
            foreign.validate_against(&request),
            Err(NormalizedDocumentShapeError::UnknownSourceRecord)
        );
        let blank_revision = NormalizedDocument {
            mapping_revision: " ".into(),
            ..document()
        };
        assert_eq!(
            blank_revision.validate_against(&request),
            Err(NormalizedDocumentShapeError::Blank("mapping_revision"))
        );

        let normalization = NormalizationReceipt {
            document_id: doc.document_id.clone(),
            source_digest: doc.source_digest,
            mapping_revision: doc.mapping_revision.clone(),
            atom_ids: doc.atom_ids.clone(),
            concept_ids: doc.concept_ids.clone(),
        };
        let encoded = serde_json::to_value(&normalization).unwrap();
        assert_eq!(
            serde_json::from_value::<NormalizationReceipt>(encoded).unwrap(),
            normalization
        );

        let accepted = SourceIngestionOutcome::Accepted(Box::new(accepted()));
        let first_batch_quarantine =
            SourceIngestionOutcome::Quarantined(Box::new(QuarantineReceipt {
                reason: QuarantineReason::NormalizationFailed,
                rule_id: "complete_document".into(),
                source_digest: digest(6),
                mapping_revision: "rev-3".into(),
                restricted_evidence_ref: "evidence:restricted/7".into(),
                replay: ReplayDisposition::Replayable,
                prior_accepted_checkpoint: None,
                committed_graph_version: 10,
            }));
        for outcome in [&accepted, &first_batch_quarantine] {
            let encoded = serde_json::to_value(outcome).unwrap();
            assert_eq!(
                &serde_json::from_value::<SourceIngestionOutcome>(encoded).unwrap(),
                outcome
            );
        }
        let encoded = serde_json::to_value(&first_batch_quarantine).unwrap();
        assert_eq!(encoded["outcome"], "quarantined");
        assert!(encoded["receipt"]["prior_accepted_checkpoint"].is_null());
        assert!(encoded["receipt"].get("accepted_checkpoint").is_none());
        assert_eq!(
            serde_json::to_value(&accepted).unwrap()["outcome"],
            "accepted"
        );
    }
}
