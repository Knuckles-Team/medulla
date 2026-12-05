//! The self-contained leaf items of the change-envelope contract
//! (MEDULLA-CONTRACT-R076.3 row 8): cursor and position types, blob references,
//! the feature/evidence/policy/lineage/privacy records, the commit receipt and
//! the cursor comparison.
//!
//! They moved with the result contract because the moved partitions reference
//! them (blob_contract implements `ModalityContract` for `BlobReference`,
//! result_contract::transactions carries `ChangeEnvelopeCommit` and the fan-out
//! report, result_contract::graph carries the records) and the origin-side
//! declarations that remain (the stayed `query`/`storage` result domains, the
//! envelope aggregate, its validation, drafts and material class) reach them
//! through the dependency edge back up. The envelope aggregate itself stays
//! with the Method registry: `ChangeEnvelope` embeds `MutationBatch`, which is
//! welded to the `Method` enum, and the envelope validation screens methods.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum CursorPosition {
    Sequence(u64),
    TimestampMillis(i64),
    /// Provider-defined cursors are never ordered lexically.
    Opaque {
        /// Stable provider cursor type (for example `page_token_v2`).
        cursor_type: String,
        value: String,
    },
}

impl CursorPosition {
    pub fn advances(&self, previous: &Self) -> bool {
        match (self, previous) {
            (Self::Sequence(next), Self::Sequence(prior)) => next > prior,
            (Self::TimestampMillis(next), Self::TimestampMillis(prior)) => next > prior,
            (
                Self::Opaque {
                    cursor_type: next_type,
                    value: next,
                },
                Self::Opaque {
                    cursor_type: prior_type,
                    value: prior,
                },
            ) => next_type == prior_type && !next.is_empty() && next != prior,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ChangeCursor {
    pub source: String,
    #[serde(default)]
    pub partition: String,
    pub position: CursorPosition,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_previous: Option<CursorPosition>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ContentVersionPosition {
    Sequence(u64),
    TimestampMillis(i64),
    Opaque { version_type: String, value: String },
}

impl ContentVersionPosition {
    pub fn advances(&self, previous: &Self) -> bool {
        match (self, previous) {
            (Self::Sequence(next), Self::Sequence(prior)) => next > prior,
            (Self::TimestampMillis(next), Self::TimestampMillis(prior)) => next > prior,
            (
                Self::Opaque {
                    version_type: next_type,
                    value: next,
                },
                Self::Opaque {
                    version_type: prior_type,
                    value: prior,
                },
            ) => next_type == prior_type && !next.is_empty() && next != prior,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ContentVersion {
    pub object_id: String,
    pub digest_algorithm: String,
    pub digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_digest: Option<String>,
    /// Typed source-side version. It is never compared lexically.
    pub source_version: ContentVersionPosition,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum MaterialOperation {
    Upsert,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct BlobReference {
    pub blob_id: String,
    pub operation: MaterialOperation,
    pub digest_algorithm: String,
    pub digest: String,
    pub media_type: String,
    pub length: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FeatureRecord {
    pub feature_id: String,
    pub operation: MaterialOperation,
    pub object_id: String,
    pub kind: String,
    #[cfg_attr(feature = "contract-schema", schemars(with = "Vec<u8>"))]
    #[serde(with = "serde_bytes")]
    pub value_msgpack: Vec<u8>,
    pub model_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EvidenceRecord {
    pub evidence_id: String,
    pub operation: MaterialOperation,
    pub object_id: String,
    pub modality: String,
    #[cfg_attr(feature = "contract-schema", schemars(with = "Vec<u8>"))]
    #[serde(with = "serde_bytes")]
    pub locus_msgpack: Vec<u8>,
    pub content_digest: String,
}

/// Policy rows carry an opaque subject-set digest, never raw principals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PolicyRecord {
    pub policy_id: String,
    pub operation: MaterialOperation,
    pub object_id: String,
    pub tenant: String,
    pub classification: String,
    pub policy_version: String,
    pub subject_set_digest: String,
    #[serde(default)]
    pub retention_policy: String,
    #[serde(default)]
    pub legal_hold: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct LineageRecord {
    pub lineage_id: String,
    pub operation: MaterialOperation,
    pub object_id: String,
    pub source_artifact_digest: String,
    pub transform_name: String,
    pub transform_version: String,
    pub parent_content_digests: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PrivacyAttestation {
    pub policy_version: String,
    pub sanitizer_version: String,
    pub sanitized_payload_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ChangeEnvelopeCommit {
    pub envelope_id: String,
    pub batch_id: String,
    pub content_version: ContentVersion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<ChangeCursor>,
    pub outbox_count: u32,
    pub replayed: bool,
}

pub fn compare_cursor_positions(left: &CursorPosition, right: &CursorPosition) -> Option<Ordering> {
    match (left, right) {
        (CursorPosition::Sequence(a), CursorPosition::Sequence(b)) => Some(a.cmp(b)),
        (CursorPosition::TimestampMillis(a), CursorPosition::TimestampMillis(b)) => Some(a.cmp(b)),
        _ => None,
    }
}
