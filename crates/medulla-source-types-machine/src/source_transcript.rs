//! Source transcript threads and messages (MEDULLA-INGEST-WORKER-R003.13).
//!
//! Tenant and policy identity are not fields: the server derives them from
//! verified authority. The connector and stream must match the validated
//! source request. The validator and its refusals are later rows (R003.14 to
//! R003.18).

use serde::{Deserialize, Serialize};

use crate::source_ingestion::SourceIngestionRequest;
use medulla_types_contract::contract::{Digest256, ResourceId};

/// Maximum messages one thread may reference.
pub const MAX_THREAD_MESSAGES: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TranscriptRole {
    System,
    User,
    Assistant,
    Tool,
}

/// Where a transcript message was read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TranscriptProvenance {
    pub source_record_id: String,
    pub source_uri: String,
}

/// One message of a source transcript. Event time is when it happened at the
/// source; storage time is when the source stored it. Both are milliseconds
/// since the Unix epoch and are never conflated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TranscriptMessage {
    pub connector: ResourceId,
    pub stream: ResourceId,
    pub session_id: String,
    pub message_id: String,
    pub role: TranscriptRole,
    pub event_time_ms: i64,
    pub storage_time_ms: i64,
    /// Time inside the narrated story, when the source supplies one
    /// (MEDULLA-MEDIA-VOCAB-R654). Absent stays absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrative_time_ms: Option<i64>,
    pub text: String,
    /// The participant who spoke the turn; absent when the source names no speaker
    /// (MEDULLA-DECISION-ENGINE-R617.8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<medulla_work_types::participant::ParticipantId>,
    #[serde(default)]
    pub concept_refs: Vec<String>,
    pub provenance: TranscriptProvenance,
}

/// One source session: an ordered list of message references.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TranscriptThread {
    pub connector: ResourceId,
    pub stream: ResourceId,
    pub session_id: String,
    /// Message ids in source order.
    pub message_ids: Vec<String>,
}

/// Why a transcript record does not fit its source request.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TranscriptShapeError {
    #[error("{0} must not be blank")]
    Blank(&'static str),
    #[error("transcript connector or stream does not match the source request")]
    SourceMismatch,
    #[error("thread references more than {MAX_THREAD_MESSAGES} messages")]
    TooManyMessages,
    #[error("thread references message {0} more than once")]
    RepeatedMessage(String),
}

/// The header of a transcripts batch: the declared source format and the one thread
/// (MEDULLA-INGEST-WORKER-R003.15). The dialect is a provenance label: the producer has already
/// parsed the source lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TranscriptHeader {
    pub dialect: String,
    pub thread: TranscriptThread,
}

/// One item of a transcripts batch, externally tagged in snake case. Item 0 is the one `thread`
/// item and every later item is a `message` item (MEDULLA-INGEST-WORKER-R003.15).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TranscriptItem {
    Thread(TranscriptHeader),
    Message(TranscriptMessage),
}

/// The evidence of an accepted `transcripts` batch (MEDULLA-INGEST-WORKER-R003.17): the thread it
/// wrote and what was written, never message text. `source_digest` is the digest of the batch
/// the thread came from and `accepted_checkpoint_digest` the checkpoint the batch accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TranscriptReceipt {
    pub connector: ResourceId,
    pub stream: ResourceId,
    pub session_id: String,
    pub source_digest: Digest256,
    pub dialect: String,
    pub message_count: u64,
    pub concept_link_count: u64,
    pub accepted_checkpoint_digest: Digest256,
}

/// The stored policy action a transcript read needs (MEDULLA-INGEST-WORKER-R003.17.1). It is
/// held exactly (or through a wildcard of its domain): `kg:read` does not imply it.
pub const TRANSCRIPT_READ_ACTION: &str = "source:transcript:read";

/// Messages one `TranscriptRead` answers when it names no limit.
pub const TRANSCRIPT_READ_DEFAULT_LIMIT: u32 = 200;

/// The most messages one `TranscriptRead` answers.
pub const TRANSCRIPT_READ_MAX_LIMIT: u32 = 1_000;

/// What one `TranscriptRead` names: the thread by its source identity, and the page. Tenant and
/// graph are never fields: they come from verified authority.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptReadRequest {
    pub connector: ResourceId,
    pub stream: ResourceId,
    pub session_id: String,
    pub after_sequence: Option<u64>,
    pub limit: Option<u32>,
}

/// One stored message of a thread as a `TranscriptRead` returns it: the text, the clocks the
/// source supplied (absent stays absent), the concept links and the provenance it was read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TranscriptReadMessage {
    pub message_id: String,
    /// The 0-based position in the thread.
    pub sequence: u64,
    pub role: TranscriptRole,
    pub text: String,
    pub source_record_id: String,
    pub source_uri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_time_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event_time_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub narrative_time_ms: Option<i64>,
    #[serde(default)]
    pub concept_refs: Vec<String>,
}

/// One page of a stored thread, in thread order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TranscriptThreadRead {
    pub thread_id: String,
    pub dialect: String,
    pub message_count: u64,
    pub messages: Vec<TranscriptReadMessage>,
    /// The `after_sequence` of the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_after_sequence: Option<u64>,
}

/// What `TranscriptRead` answers: the thread page, or `None` when no thread of that identity is
/// stored or visible to the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TranscriptReadView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<TranscriptThreadRead>,
}

/// A transcript refusal with a stable wire code (MEDULLA-INGEST-WORKER-R003.16). Each happens
/// before any graph mutation and publishes no thread, message or concept link.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TranscriptIngestError {
    /// The declared format is not in `TranscriptDialect::ALL`.
    #[error("TRANSCRIPT_UNKNOWN_FORMAT: transcript format {0} is not supported")]
    UnknownFormat(String),
    /// `event_time_ms` of zero or below is missing.
    #[error("TRANSCRIPT_MISSING_EVENT_TIME: message {0} has no event time")]
    MissingEventTime(String),
    /// A message id seen before with different content; the same content is an idempotent no-op.
    #[error(
        "TRANSCRIPT_DUPLICATE_MESSAGE_CONFLICT: message {0} was sent twice with different content"
    )]
    DuplicateMessageConflict(String),
    /// A concept reference that does not resolve to a node visible to the caller.
    #[error("TRANSCRIPT_FOREIGN_CONCEPT: concept {0} is not visible to the caller")]
    ForeignConcept(String),
}

impl TranscriptIngestError {
    /// The stable wire code: the text before the first colon of the message.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownFormat(_) => "TRANSCRIPT_UNKNOWN_FORMAT",
            Self::MissingEventTime(_) => "TRANSCRIPT_MISSING_EVENT_TIME",
            Self::DuplicateMessageConflict(_) => "TRANSCRIPT_DUPLICATE_MESSAGE_CONFLICT",
            Self::ForeignConcept(_) => "TRANSCRIPT_FOREIGN_CONCEPT",
        }
    }
}

fn matches_request(
    connector: &ResourceId,
    stream: &ResourceId,
    request: &SourceIngestionRequest,
) -> Result<(), TranscriptShapeError> {
    let batch = request.as_batch();
    if connector != &batch.connector || stream != &batch.provider_checkpoint.stream {
        return Err(TranscriptShapeError::SourceMismatch);
    }
    Ok(())
}

impl TranscriptMessage {
    pub fn validate_against(
        &self,
        request: &SourceIngestionRequest,
    ) -> Result<(), TranscriptShapeError> {
        if self.session_id.trim().is_empty() {
            return Err(TranscriptShapeError::Blank("session_id"));
        }
        if self.message_id.trim().is_empty() {
            return Err(TranscriptShapeError::Blank("message_id"));
        }
        matches_request(&self.connector, &self.stream, request)
    }
}

impl TranscriptThread {
    pub fn validate_against(
        &self,
        request: &SourceIngestionRequest,
    ) -> Result<(), TranscriptShapeError> {
        if self.session_id.trim().is_empty() {
            return Err(TranscriptShapeError::Blank("session_id"));
        }
        if self.message_ids.len() > MAX_THREAD_MESSAGES {
            return Err(TranscriptShapeError::TooManyMessages);
        }
        let mut seen = std::collections::BTreeSet::new();
        for id in &self.message_ids {
            if id.trim().is_empty() {
                return Err(TranscriptShapeError::Blank("message_ids"));
            }
            if !seen.insert(id) {
                return Err(TranscriptShapeError::RepeatedMessage(id.clone()));
            }
        }
        matches_request(&self.connector, &self.stream, request)
    }
}

/// The three clocks of a transcript segment (MEDULLA-MEDIA-VOCAB-R654):
/// `(property, source payload field)`. Each property has `<property>_source`
/// and `<property>_provenance` companions declared in `media-v1.ttl`.
pub const SEGMENT_CLOCKS: [(&str, &str); 3] = [
    ("storage_time", "storage_time_ms"),
    ("event_time", "event_time_ms"),
    ("narrative_time", "narrative_time_ms"),
];

/// Typed clock properties of one transcript segment, read from the source
/// payload. A clock the source does not supply (or supplies as a non-integer)
/// stays absent: nothing is derived or filled from another clock.
pub fn segment_clock_properties(
    payload: &serde_json::Map<String, serde_json::Value>,
    provenance: &crate::source_ingestion::SourceRecordProvenance,
) -> serde_json::Map<String, serde_json::Value> {
    let mut out = serde_json::Map::new();
    for (property, field) in SEGMENT_CLOCKS {
        let Some(value) = payload.get(field).and_then(serde_json::Value::as_i64) else {
            continue;
        };
        out.insert(property.into(), value.into());
        out.insert(
            format!("{property}_source"),
            format!("{}/{}", provenance.server, provenance.tool).into(),
        );
        out.insert(
            format!("{property}_provenance"),
            provenance.source_uri.clone().into(),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::source_ingestion::{
        SourceCheckpoint, SourceIngestionBatch, SourceIngestionMode, SourceJson, SourceRecord,
        SourceRecordProvenance,
    };
    use medulla_types_contract::{contract::BoundedVec, contract::Digest256};

    fn rid(value: &str) -> ResourceId {
        ResourceId::new(value).unwrap()
    }

    fn request() -> SourceIngestionRequest {
        SourceIngestionRequest::new(SourceIngestionBatch {
            connector: rid("chat"),
            mode: SourceIngestionMode::Delta,
            strict_schema: true,
            records: BoundedVec::new(vec![SourceRecord {
                stream: rid("sessions"),
                record_id: "s1/m1".into(),
                mapping_reference: "connector:chat#mappings/message".into(),
                payload: SourceJson::new(json!({"text": "hello"})).unwrap(),
                updated_at: None,
                provenance: SourceRecordProvenance {
                    connector: rid("chat"),
                    adapter_kind: rid("mcp"),
                    server: "chat-server".into(),
                    tool: "list_messages".into(),
                    tool_schema_sha256: Digest256::from_bytes([1; 32]),
                    source_uri: "chat://s1/m1".into(),
                },
                column_profiles: Default::default(),
            }])
            .unwrap(),
            relationships: BoundedVec::new(Vec::new()).unwrap(),
            provider_checkpoint: SourceCheckpoint {
                stream: rid("sessions"),
                position: SourceJson::new(json!({"after": "m1"})).unwrap(),
                content_hash: None,
                watermark: None,
                pending_watermark: None,
            },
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

    fn message() -> TranscriptMessage {
        TranscriptMessage {
            connector: rid("chat"),
            stream: rid("sessions"),
            session_id: "s1".into(),
            message_id: "m1".into(),
            role: TranscriptRole::Assistant,
            event_time_ms: 1_700_000_000_000,
            storage_time_ms: 1_700_000_005_000,
            narrative_time_ms: None,
            text: "hello".into(),
            speaker: None,
            concept_refs: vec!["concept:greeting".into()],
            provenance: TranscriptProvenance {
                source_record_id: "s1/m1".into(),
                source_uri: "chat://s1/m1".into(),
            },
        }
    }

    // spec: MEDULLA-INGEST-WORKER-R003.13
    #[test]
    fn transcript_round_trips() {
        let request = request();
        let msg = message();
        assert_eq!(msg.validate_against(&request), Ok(()));
        let encoded = serde_json::to_value(&msg).unwrap();
        assert_eq!(encoded["role"], "assistant");
        assert_eq!(
            serde_json::from_value::<TranscriptMessage>(encoded.clone()).unwrap(),
            msg
        );
        for role in ["system", "user", "assistant", "tool"] {
            let mut value = encoded.clone();
            value["role"] = json!(role);
            assert!(serde_json::from_value::<TranscriptMessage>(value).is_ok());
        }
        let mut bad_role = encoded.clone();
        bad_role["role"] = json!("narrator");
        assert!(serde_json::from_value::<TranscriptMessage>(bad_role).is_err());
        let mut spoofed = encoded;
        spoofed["tenant"] = json!("other");
        assert!(serde_json::from_value::<TranscriptMessage>(spoofed).is_err());

        let thread = TranscriptThread {
            connector: rid("chat"),
            stream: rid("sessions"),
            session_id: "s1".into(),
            message_ids: vec!["m1".into(), "m2".into(), "m3".into()],
        };
        assert_eq!(thread.validate_against(&request), Ok(()));
        let encoded = serde_json::to_value(&thread).unwrap();
        let decoded: TranscriptThread = serde_json::from_value(encoded).unwrap();
        assert_eq!(
            decoded.message_ids,
            ["m1", "m2", "m3"],
            "order is preserved"
        );

        let other_stream = TranscriptMessage {
            stream: rid("other"),
            ..message()
        };
        assert_eq!(
            other_stream.validate_against(&request),
            Err(TranscriptShapeError::SourceMismatch)
        );
        let other_connector = TranscriptThread {
            connector: rid("mail"),
            ..thread.clone()
        };
        assert_eq!(
            other_connector.validate_against(&request),
            Err(TranscriptShapeError::SourceMismatch)
        );
        let repeated = TranscriptThread {
            message_ids: vec!["m1".into(), "m1".into()],
            ..thread
        };
        assert_eq!(
            repeated.validate_against(&request),
            Err(TranscriptShapeError::RepeatedMessage("m1".into()))
        );
    }
}
