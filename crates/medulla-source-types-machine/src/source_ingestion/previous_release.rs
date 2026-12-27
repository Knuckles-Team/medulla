//! The accepted receipt in the form of release 3.3.5 (MEDULLA-CONTRACT-R081.5).
//!
//! The client of that release reads the plain receipt, without an outcome around it, and refuses
//! a field it does not know. The struct names exactly the fields of that release, so a field
//! added later never reaches it.

use serde::Serialize;

use super::{
    column_profile, RawAdmissionReceipt, RawRelationshipAdmissionReceipt, SourceCheckpoint,
    SourceIngestionDisposition, SourceIngestionMode, SourceIngestionReceipt, SourceMappingKind,
    SourceMappingReceipt, SourceRelationshipTombstoneReceipt, SourceTombstoneReceipt, StreamDrift,
};
use medulla_catalog_types::connector_pack::McpCatalogSnapshotBinding;
use medulla_ingestion_types::source_governance::GovernanceReport;
use medulla_types::ingest_materialize::{ClassReport, IngestBatchReport};
use medulla_types_contract::contract::Digest256;

/// The two digests of a connector's current pack.
#[derive(Debug, Clone, Copy)]
pub struct CurrentPack {
    pub content_digest: Digest256,
    pub pack_digest: Digest256,
}

/// The accepted receipt of one batch, as release 3.3.5 answers it.
#[derive(Debug, Serialize)]
pub struct ReceiptForm335<'a> {
    receipt_id: &'a str,
    disposition: SourceIngestionDisposition,
    mode: &'a SourceIngestionMode,
    batch_digest: Digest256,
    mappings: Vec<MappingForm335<'a>>,
    raw_admissions: &'a [RawAdmissionReceipt],
    relationship_raw_admissions: &'a [RawRelationshipAdmissionReceipt],
    tombstones: &'a [SourceTombstoneReceipt],
    relationship_tombstones: &'a [SourceRelationshipTombstoneReceipt],
    accepted_checkpoint: &'a SourceCheckpoint,
    accepted_checkpoint_digest: Digest256,
    content_hash: Option<Digest256>,
    live_set_digest: Option<Digest256>,
    relationship_live_set_digest: Option<Digest256>,
    affected_count: u64,
    relationship_count: u64,
    tombstoned_count: u64,
    relationship_tombstoned_count: u64,
    governance: &'a GovernanceReport,
    report: &'a IngestBatchReport,
    classes: &'a [ClassReport],
    committed_graph_version: u64,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    drift: &'a [StreamDrift],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    column_exclusions: &'a [column_profile::ColumnExclusion],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    embedding_set: &'a [column_profile::EmbeddingSetEntry],
    stream_object_id: &'a str,
    previous_content_digest: Option<Digest256>,
    receipt_digest: Digest256,
}

/// One mapping of the batch. A connector compares `connector_pack_digest` with the pack digest
/// it read from the status, so it is the digest of the pack and not of its content.
///
/// The receipt stores the content digest only. When the current pack has other content, as in a
/// replay after a new import, the mapping keeps the content digest: it equals no pack digest, so
/// the connector sees the difference.
#[derive(Debug, Serialize)]
struct MappingForm335<'a> {
    kind: &'a SourceMappingKind,
    mapping_reference: &'a str,
    mapping_digest: Digest256,
    connector_pack_digest: Digest256,
    catalog: &'a McpCatalogSnapshotBinding,
}

impl<'a> ReceiptForm335<'a> {
    /// `receipt` in the form of release 3.3.5; `current` is the connector's current pack.
    pub fn new(receipt: &'a SourceIngestionReceipt, current: Option<CurrentPack>) -> Self {
        let pack_digest = |content: Digest256| match current {
            Some(pack) if pack.content_digest == content => pack.pack_digest,
            _ => content,
        };
        let mapping = |row: &'a SourceMappingReceipt| MappingForm335 {
            kind: &row.kind,
            mapping_reference: &row.mapping_reference,
            mapping_digest: row.mapping_digest,
            connector_pack_digest: pack_digest(row.connector_pack_content_digest),
            catalog: &row.catalog,
        };
        Self {
            receipt_id: &receipt.receipt_id,
            // That release knows two values; the refused records are in its counts.
            disposition: match receipt.disposition {
                SourceIngestionDisposition::CommittedWithRefusals => {
                    SourceIngestionDisposition::Committed
                }
                other => other,
            },
            mode: &receipt.mode,
            batch_digest: receipt.batch_digest,
            mappings: receipt.mappings.as_slice().iter().map(mapping).collect(),
            raw_admissions: receipt.raw_admissions.as_slice(),
            relationship_raw_admissions: receipt.relationship_raw_admissions.as_slice(),
            tombstones: receipt.tombstones.as_slice(),
            relationship_tombstones: receipt.relationship_tombstones.as_slice(),
            accepted_checkpoint: &receipt.accepted_checkpoint,
            accepted_checkpoint_digest: receipt.accepted_checkpoint_digest,
            content_hash: receipt.content_hash,
            live_set_digest: receipt.live_set_digest,
            relationship_live_set_digest: receipt.relationship_live_set_digest,
            affected_count: receipt.affected_count,
            relationship_count: receipt.relationship_count,
            tombstoned_count: receipt.tombstoned_count,
            relationship_tombstoned_count: receipt.relationship_tombstoned_count,
            governance: &receipt.governance,
            report: &receipt.report,
            classes: receipt.classes.as_slice(),
            committed_graph_version: receipt.committed_graph_version,
            drift: &receipt.drift,
            column_exclusions: &receipt.column_exclusions,
            embedding_set: &receipt.embedding_set,
            stream_object_id: &receipt.stream_object_id,
            previous_content_digest: receipt.previous_content_digest,
            receipt_digest: receipt.receipt_digest,
        }
    }
}
