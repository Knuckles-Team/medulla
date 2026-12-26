//! Batch kind and typed batch extension of `SourceIngest`
//! (MEDULLA-INGEST-WORKER-R902.3.1).
//!
//! `Records` is the classic record batch. Every other kind carries its payload
//! in exactly one matching [`SourceBatchExtension`] variant and no records,
//! relationships, withdrawals or live ids.

use medulla_method_contract::contract::{BoundedVec, ServerErrorCode};
use serde::{Deserialize, Serialize};

use super::{SourceEntityRef, SourceIngestionBatch, SourceJson};

pub const MAX_ACCESS_SNAPSHOTS: usize = 1_024;
pub const MAX_SOURCE_GROUPS: usize = 64;
pub const MAX_ENUMERATION_IDS: usize = 16_384;
pub const MAX_CONTAINERS: usize = 1_024;
pub const MAX_PROPOSALS: usize = 64;
pub const MAX_FACTS: usize = 1_024;
pub const MAX_TRANSCRIPT_MESSAGES: usize = 1_024;
pub const MAX_SKILL_DOCUMENTS: usize = 64;
/// Most action records one `action_records` batch carries (MEDULLA-DECISION-ENGINE-R869.2).
pub const MAX_ACTION_RECORDS: usize = 256;
/// Most derived fragments one `derived_fragments` batch carries (MEDULLA-INGEST-WORKER-R922.1).
pub const MAX_DERIVED_FRAGMENTS: usize = 1_024;
/// Most bytes of derived text one fragment holds (MEDULLA-INGEST-WORKER-R922.1).
pub const MAX_DERIVED_TEXT_BYTES: usize = 65_536;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SourceBatchKind {
    #[default]
    Records,
    Access,
    Groups,
    Enumeration,
    Containers,
    Proposals,
    Facts,
    Transcripts,
    SkillDocuments,
    ActionRecords,
    DerivedFragments,
}

/// How a derived fragment's text was produced (MEDULLA-INGEST-WORKER-R922.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum Derivation {
    /// Characters read from an image.
    Ocr,
    /// A description of an image written by a vision model.
    VisionDescription,
}

/// The model that produced derived text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ModelProvenance {
    pub model_id: String,
    pub model_revision: String,
    #[serde(default)]
    pub prompt_digest: Option<String>,
}

/// The text of one visual unit, with the model that produced it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DerivedFragment {
    pub unit_id: String,
    pub text: String,
    pub derivation: Derivation,
    pub model: ModelProvenance,
    pub confidence: f64,
}

// `confidence` is checked finite by `DerivedFragmentBatch::validate`, so equality is total.
impl Eq for DerivedFragment {}

/// The derived text of the visual units of one document (MEDULLA-INGEST-WORKER-R922.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DerivedFragmentBatch {
    pub document_id: String,
    /// The SHA-256 of the file the units were listed from, in lowercase hex.
    pub file_sha256: String,
    pub items: Vec<DerivedFragment>,
}

fn invalid(detail: String) -> String {
    format!("INVALID_ARGUMENT: {detail}")
}

impl DerivedFragmentBatch {
    /// Check the shapes: 1 to 1,024 items, text of 1 to 65,536 bytes, confidence in [0, 1],
    /// and a named model. A bound outside these is `INVALID_ARGUMENT`; a blank model is
    /// `DERIVED_PROVENANCE_MISSING` naming the item index (MEDULLA-INGEST-WORKER-R922.4).
    pub fn validate(&self) -> Result<(), String> {
        if self.document_id.trim().is_empty() {
            return Err(invalid("document_id must not be blank".into()));
        }
        let hex = self.file_sha256.as_bytes();
        if hex.len() != 64 || !hex.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(invalid(
                "file_sha256 must be 64 lowercase hex digits".into(),
            ));
        }
        if self.items.is_empty() || self.items.len() > MAX_DERIVED_FRAGMENTS {
            return Err(invalid(format!(
                "a derived batch holds 1 to {MAX_DERIVED_FRAGMENTS} items"
            )));
        }
        for (index, item) in self.items.iter().enumerate() {
            if item.unit_id.trim().is_empty() {
                return Err(invalid(format!("item {index} has a blank unit_id")));
            }
            if item.text.is_empty() || item.text.len() > MAX_DERIVED_TEXT_BYTES {
                return Err(invalid(format!(
                    "item {index} text must hold 1 to {MAX_DERIVED_TEXT_BYTES} bytes"
                )));
            }
            if !(0.0..=1.0).contains(&item.confidence) {
                return Err(invalid(format!(
                    "item {index} confidence is outside [0, 1]"
                )));
            }
            let blank = |value: &str| value.trim().is_empty();
            if blank(&item.model.model_id)
                || blank(&item.model.model_revision)
                || item.model.prompt_digest.as_deref().is_some_and(blank)
            {
                return Err(format!(
                    "{}: item {index} names no model",
                    ServerErrorCode::DerivedProvenanceMissing.as_str()
                ));
            }
        }
        Ok(())
    }
}

/// One page of an identifier-only enumeration run (MEDULLA-INGEST-WORKER-R903.2).
/// Pages of one `run_id` are numbered from zero; the page flagged `last_page`
/// closes the run. `complete` is the provider's statement that the run listed
/// every identifier, and `ids_digest` (required on the last page) is the digest
/// of the sorted identifier digests of the whole run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EnumerationPage {
    pub run_id: String,
    pub page: u32,
    pub last_page: bool,
    pub complete: bool,
    #[serde(default)]
    pub ids_digest: Option<String>,
    pub ids: BoundedVec<SourceEntityRef, MAX_ENUMERATION_IDS>,
}

/// One skill document of a `skill_documents` batch (MEDULLA-REPO-INGEST-R002.1.6): the
/// directory it belongs to and its text. A skill document is a typed item of its own
/// batch kind, never a mapped record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SkillDocumentItem {
    pub directory_ref: String,
    pub text: String,
}

/// The body of the `facts` extension (MEDULLA-INGEST-WORKER-R921.1): the typed batch header and the
/// facts, each element opaque JSON until `decode_facts` types it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FactsBody {
    #[serde(default)]
    pub header: medulla_ingestion_types::extracted_fact::FactBatchHeader,
    pub facts: BoundedVec<SourceJson, MAX_FACTS>,
}

/// One variant per non-record kind. Element payloads stay opaque JSON here;
/// the row that owns each kind types its elements at admission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SourceBatchExtension {
    Access(BoundedVec<SourceJson, MAX_ACCESS_SNAPSHOTS>),
    Groups(BoundedVec<SourceJson, MAX_SOURCE_GROUPS>),
    Enumeration(EnumerationPage),
    Containers(BoundedVec<SourceJson, MAX_CONTAINERS>),
    Proposals(BoundedVec<SourceJson, MAX_PROPOSALS>),
    Facts(FactsBody),
    Transcripts(BoundedVec<SourceJson, MAX_TRANSCRIPT_MESSAGES>),
    SkillDocuments(BoundedVec<SourceJson, MAX_SKILL_DOCUMENTS>),
    ActionRecords(BoundedVec<SourceJson, MAX_ACTION_RECORDS>),
    DerivedFragments(DerivedFragmentBatch),
}

impl SourceBatchExtension {
    pub fn kind(&self) -> SourceBatchKind {
        match self {
            Self::Access(_) => SourceBatchKind::Access,
            Self::Groups(_) => SourceBatchKind::Groups,
            Self::Enumeration(_) => SourceBatchKind::Enumeration,
            Self::Containers(_) => SourceBatchKind::Containers,
            Self::Proposals(_) => SourceBatchKind::Proposals,
            Self::Facts(_) => SourceBatchKind::Facts,
            Self::Transcripts(_) => SourceBatchKind::Transcripts,
            Self::SkillDocuments(_) => SourceBatchKind::SkillDocuments,
            Self::ActionRecords(_) => SourceBatchKind::ActionRecords,
            Self::DerivedFragments(_) => SourceBatchKind::DerivedFragments,
        }
    }
}

fn mismatch(detail: &str) -> String {
    format!(
        "{}: {detail}",
        ServerErrorCode::SourceBatchKindMismatch.as_str()
    )
}

/// `Records` takes no extension; every other kind takes its matching variant
/// and nothing else.
pub(super) fn validate_kind(batch: &SourceIngestionBatch) -> Result<(), String> {
    let extension_kind = batch.extension.as_ref().map(SourceBatchExtension::kind);
    if let Some(chunk) = &batch.source_chunk {
        if batch.kind != SourceBatchKind::Facts {
            return Err(mismatch("source_chunk is valid only on a facts batch"));
        }
        if chunk.trim().is_empty() {
            return Err(mismatch("source_chunk must not be blank"));
        }
    }
    if batch.kind == SourceBatchKind::Records {
        return extension_kind.map_or(Ok(()), |_| {
            Err(mismatch("records batch carries an extension"))
        });
    }
    if extension_kind != Some(batch.kind) {
        return Err(mismatch("batch kind needs its matching extension"));
    }
    let live_ids = batch
        .authoritative_live_ids
        .as_ref()
        .map_or(0, |ids| ids.len());
    let carried = batch.records.len() + batch.relationships.len() + batch.withdrawals.len();
    if carried + live_ids > 0 {
        return Err(mismatch("non-record batch carries record fields"));
    }
    if let Some(SourceBatchExtension::DerivedFragments(derived)) = &batch.extension {
        derived.validate()?;
    }
    Ok(())
}

#[cfg(test)]
mod facts_body_tests {
    use super::*;

    // spec: MEDULLA-INGEST-WORKER-R921.1
    #[test]
    fn facts_extension_is_a_typed_header_and_facts_body() {
        let vector = serde_json::json!({
            "facts": {
                "header": {"admission": "ontology", "drain_id": "d1"},
                "facts": [{"subject": "a", "predicate": "p", "object": "b"}]
            }
        });
        let extension: SourceBatchExtension = serde_json::from_value(vector.clone()).unwrap();
        assert_eq!(extension.kind(), SourceBatchKind::Facts);
        assert_eq!(serde_json::to_value(&extension).unwrap(), vector);
        // A body without a header is a grounded batch.
        let bare: SourceBatchExtension =
            serde_json::from_value(serde_json::json!({"facts": {"facts": []}})).unwrap();
        let SourceBatchExtension::Facts(body) = bare else {
            panic!("facts extension")
        };
        assert_eq!(body.header, Default::default());
        // The old bare array, and a header element inside it, are refused.
        assert!(serde_json::from_value::<SourceBatchExtension>(
            serde_json::json!({"facts": [{"batch": {"admission": "ontology"}}]})
        )
        .is_err());
        assert!(serde_json::from_value::<SourceBatchExtension>(
            serde_json::json!({"facts": {"header": {"batch": 1}, "facts": []}})
        )
        .is_err());
    }
}
