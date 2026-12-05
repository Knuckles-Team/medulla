//! Corpus retrieval wire types (MEDULLA-FEDERATED-QUERY-R653.1).
//!
//! They live below the protocol crate because `Method::CorpusRetrieve` carries
//! the request; `medulla-plan` re-exports them and owns the mode functions.

use serde::{Deserialize, Serialize};

/// Default row cap of a corpus request.
pub const DEFAULT_LIMIT: u32 = 50;
/// Largest accepted row cap.
pub const MAX_LIMIT: u32 = 500;
/// Largest accepted grep pattern, in bytes.
pub const MAX_PATTERN_BYTES: usize = 1_024;
/// Default passage cap of an entity request (MEDULLA-FEDERATED-QUERY-R653.11).
pub const DEFAULT_PASSAGE_LIMIT: u32 = 10;
/// Largest accepted passage cap.
pub const MAX_PASSAGE_LIMIT: u32 = 100;

/// The retrieval mode of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum CorpusMode {
    Grep,
    Entity,
    Session,
    Lineage,
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

fn default_passage_limit() -> u32 {
    DEFAULT_PASSAGE_LIMIT
}

fn is_default_passage_limit(limit: &u32) -> bool {
    *limit == DEFAULT_PASSAGE_LIMIT
}

/// A served `CorpusRetrieve` request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CorpusRequest {
    pub mode: CorpusMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_ref: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: u32,
    /// Passages an entity answer returns, in `[0, 100]`; 0 returns none
    /// (MEDULLA-FEDERATED-QUERY-R653.11).
    #[serde(
        default = "default_passage_limit",
        skip_serializing_if = "is_default_passage_limit"
    )]
    pub passage_limit: u32,
}

/// Why a [`CorpusRequest`] is not well formed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorpusRequestError {
    /// `limit` is outside `[1, MAX_LIMIT]`.
    LimitOutOfRange(u32),
    /// `pattern` is longer than [`MAX_PATTERN_BYTES`].
    PatternTooLong(usize),
    /// `passage_limit` is above [`MAX_PASSAGE_LIMIT`].
    PassageLimitOutOfRange(u32),
}

impl CorpusRequest {
    /// Check the request bounds before any mode runs.
    pub fn validate(&self) -> Result<(), CorpusRequestError> {
        if !(1..=MAX_LIMIT).contains(&self.limit) {
            return Err(CorpusRequestError::LimitOutOfRange(self.limit));
        }
        if self.passage_limit > MAX_PASSAGE_LIMIT {
            return Err(CorpusRequestError::PassageLimitOutOfRange(
                self.passage_limit,
            ));
        }
        match &self.pattern {
            Some(pattern) if pattern.len() > MAX_PATTERN_BYTES => {
                Err(CorpusRequestError::PatternTooLong(pattern.len()))
            }
            _ => Ok(()),
        }
    }
}

/// One grep hit in a text field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct GrepMatch {
    pub node_id: String,
    pub field: String,
    pub line: u32,
    pub start: u32,
    pub end: u32,
    pub snippet: String,
}

/// One neighbour of an entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct Neighbour {
    pub relationship: String,
    pub node_id: String,
}

/// An entity with its neighbourhood.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EntityContext {
    pub entity: String,
    pub hops: u32,
    pub neighbours: Vec<Neighbour>,
    /// The source passages that state each returned fact
    /// (MEDULLA-FEDERATED-QUERY-R653.11).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passages: Vec<Passage>,
}

/// How a passage's text was derived from an image, and by which model
/// (MEDULLA-INGEST-WORKER-R922.7). It has the shape of `AtomDerived` of
/// `medulla-ingestion-types`, which sits above this crate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DerivedMark {
    /// `ocr` or `vision_description`.
    pub derivation: String,
    pub model_id: String,
}

/// One source passage that states a returned fact (MEDULLA-FEDERATED-QUERY-R653.11).
///
/// `via` is the path of node ids from the seed entity to the fact the passage
/// supports. A passage of an extracted atom holds `derived: None`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct Passage {
    pub atom_id: String,
    pub document_id: String,
    pub provenance_key: String,
    pub span_start: u64,
    pub span_end: u64,
    /// The source span's text, read from the document: the sentence the fact came from.
    pub text: String,
    /// The fact the passage states, as the atom of its claim reads.
    pub fact: String,
    pub heading_path: Vec<String>,
    pub chunk_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived: Option<DerivedMark>,
    pub confidence: f64,
    pub via: Vec<String>,
}

/// One turn of a session transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SessionHit {
    pub session_id: String,
    pub ordinal: u32,
    pub role: String,
    pub snippet: String,
}

/// One hop of an answer lineage path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct LineageHop {
    pub node_id: String,
    pub relationship: String,
}

/// The path from an answer back to one source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct LineagePath {
    pub answer_ref: String,
    pub hops: Vec<LineageHop>,
}

/// The rows one served `CorpusRetrieve` returns; only the field of the request's
/// mode is filled.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CorpusResult {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matches: Vec<GrepMatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<EntityContext>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub session: Vec<SessionHit>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lineage: Vec<LineagePath>,
    /// What the read covered (MEDULLA-FEDERATED-QUERY-R653.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<CorpusEvidence>,
}

/// Inline evidence of one corpus read (MEDULLA-FEDERATED-QUERY-R653.5).
///
/// It is computed per request and stored nowhere. `visibility_filter` names the
/// row-level projection the handler applied before any mode ran.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CorpusEvidence {
    pub mode: String,
    /// Nodes the mode read: text nodes for grep, turns for session, the
    /// neighbourhood for entity, nodes reached for lineage.
    pub scanned_nodes: u32,
    /// Rows returned.
    pub matches: u32,
    /// Entities the neighbour walk reached (entity mode, else 0).
    pub visited_entities: u32,
    /// Longest lineage path returned, in hops (lineage mode, else 0).
    pub lineage_hops: u32,
    pub visibility_filter: String,
    /// Candidate generators that could not run for an entity question, such as `vector`
    /// (MEDULLA-FEDERATED-QUERY-R653.12). Empty when every generator ran.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unavailable_generators: Vec<String>,
}
