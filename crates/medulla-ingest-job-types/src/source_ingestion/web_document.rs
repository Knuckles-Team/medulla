//! Document enrichment contract (MEDULLA-UNIFIED-DATA-PLANE-R651.7).
//!
//! `EnrichDocument` chunks one held Document, embeds the chunks and links
//! every chunk and vector to the Document. The receipt names the fetch
//! backend that produced the page and the embedder that produced the vectors,
//! so a citation can say where its text came from and how it was indexed.

use serde::{Deserialize, Serialize};

/// The closed set of web fetch backends (MEDULLA-UNIFIED-DATA-PLANE-R651.7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum FetchBackend {
    Webarchiver,
    Archivebox,
}

impl FetchBackend {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Webarchiver => "webarchiver",
            Self::Archivebox => "archivebox",
        }
    }

    /// Parse a stored backend name; any other value is not a backend.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "webarchiver" => Some(Self::Webarchiver),
            "archivebox" => Some(Self::Archivebox),
            _ => None,
        }
    }
}

/// Request body of `EnrichDocument`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EnrichDocumentRequest {
    /// The held Document node to enrich.
    pub document_id: String,
    /// The Document property holding its text. Absent tries `text`, then
    /// `content`, then `body`.
    #[serde(default)]
    pub text_property: Option<String>,
    /// The backend that fetched the page. Absent reads the Document's
    /// `fetch_backend` (or `backend`) property.
    #[serde(default)]
    pub fetch_backend: Option<FetchBackend>,
    /// Chunk window in UTF-8 bytes (64 to 65 536). Absent is 1 200.
    #[serde(default)]
    pub max_chunk_bytes: Option<u32>,
    /// Overlap between consecutive chunks in bytes, under half the window.
    /// Absent is 150.
    #[serde(default)]
    pub overlap_bytes: Option<u32>,
    /// The connector mapping that selects the entity IRI pattern and mapped
    /// properties of an entity document (`application/json` or
    /// `application/ld+json`). Required for such a document; ignored for text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<AlignmentMappingRef>,
}

/// An exact mapping reference of an imported connector pack
/// (`connector:<connector>#mappings/<key>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AlignmentMappingRef {
    pub connector: medulla_method_contract::contract::ResourceId,
    pub mapping_reference: String,
}

/// Result body of `EnrichDocument`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EnrichDocumentReceipt {
    pub document_id: String,
    /// The enrichment record node, keyed by the Document and its digest.
    pub enrichment_id: String,
    /// `sha256:<hex>` of the enriched text.
    pub content_digest: String,
    #[serde(default)]
    pub fetch_backend: Option<FetchBackend>,
    /// `openai-compatible` or `hash`.
    pub embedder: String,
    #[serde(default)]
    pub embedding_model: Option<String>,
    pub dimensions: u32,
    /// The chunker version tag.
    pub chunker: String,
    pub chunk_count: u32,
    pub vector_count: u32,
    /// Chunk nodes of an earlier digest of this Document that were removed.
    pub superseded_chunks: u32,
    /// True when this digest was already enriched and nothing was written.
    pub replayed: bool,
    /// Chunk node ids in document order.
    pub chunk_ids: Vec<String>,
    /// One admission verdict per chunked span, in span order
    /// (MEDULLA-DECISION-ENGINE-R079.2).
    #[serde(default)]
    pub admissions: Vec<UnitAdmission>,
    /// How many span texts this call sent to the embedder; a replay
    /// reports the original count.
    #[serde(default)]
    pub embedded_units: u32,
    /// The content classes retrieval feedback had demoted when this call
    /// ran (MEDULLA-DECISION-ENGINE-R079.5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub demoted_classes: Vec<String>,
    /// Alignment claim node ids an entity document produced
    /// (MEDULLA-DECISION-ENGINE-R099.2); empty for a text Document.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alignment_claims: Vec<String>,
    /// Refusals of the extraction enqueue that followed the enrich commit
    /// (MEDULLA-UNIFIED-DATA-PLANE-R651.7.7). The enrichment itself stands; empty when
    /// every extraction job was enqueued or already held.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// What admission decided for one span before any embedding call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AdmissionOutcome {
    /// The span was embedded.
    Admitted,
    /// The span's content class is excluded; no chunk is written.
    Excluded,
    /// The span's text is byte-identical to a span already embedded for
    /// this Document; its vector is reused and no embedding call is made.
    SkippedExact,
    /// The normalized text repeats an earlier span of this Document.
    Duplicate,
    /// Character entropy is below the floor.
    LowEntropy,
    /// The span is shorter or longer than the size bounds.
    SizeOutOfBounds,
    /// The span's content class has been embedded at volume and never cited
    /// by retrieval inside the demotion window; no embedding call is made
    /// (MEDULLA-DECISION-ENGINE-R079.5).
    Demoted,
}

/// The admission verdict of one span.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct UnitAdmission {
    /// The span's chunk ordinal.
    pub ordinal: u32,
    /// The span's content class, snake_case.
    pub class: String,
    pub outcome: AdmissionOutcome,
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R651.7.1
    #[test]
    fn web_provenance_round_trips() {
        let request = EnrichDocumentRequest {
            document_id: "doc:1".into(),
            text_property: Some("text".into()),
            fetch_backend: Some(FetchBackend::Archivebox),
            max_chunk_bytes: Some(800),
            overlap_bytes: Some(100),
            alignment: None,
        };
        let bytes = rmp_serde::to_vec_named(&request).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<EnrichDocumentRequest>(&bytes).unwrap(),
            request
        );
        let json = serde_json::to_value(&request).unwrap();
        assert_eq!(json["fetch_backend"], "archivebox");
        let unknown = serde_json::json!({"document_id": "d", "fetch_backend": "curl"});
        assert!(serde_json::from_value::<EnrichDocumentRequest>(unknown).is_err());
        let missing = serde_json::json!({"text_property": "text"});
        assert!(serde_json::from_value::<EnrichDocumentRequest>(missing).is_err());
        for backend in [FetchBackend::Webarchiver, FetchBackend::Archivebox] {
            assert_eq!(FetchBackend::parse(backend.as_str()), Some(backend));
        }
    }
}
