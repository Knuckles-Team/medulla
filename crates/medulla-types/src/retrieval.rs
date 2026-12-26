//! Chunk-encoding evidence and the served document-vector read/write types
//! (MEDULLA-FEDERATED-QUERY-R039.2.5, R039.2.6, R039.2.7).
//!
//! They live below the protocol crate because `Method::EncodeDocument` and
//! `Method::EncodedDocumentSearch` carry or return them. The recipe itself is
//! `medulla_core_lifecycle::compute::chunk_windows`; the served handler in `medulla-handler-query`
//! runs it.

use serde::{Deserialize, Serialize};

use medulla_method_contract::contract::Digest256;

/// The receipt of one document encoding: every chunk, the single stored vector and
/// the policy and generation they were published under. It is stored beside the
/// vector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EncodingReceipt {
    /// SHA-256 of the document's token ids, little-endian `u32`s in order.
    pub document_digest: String,
    /// Half-open `[start, end)` token range of every chunk, in ordinal order.
    pub token_ranges: Vec<[u64; 2]>,
    /// `local_reset` or `absolute_offset`.
    pub position_mode: String,
    /// The model revision that encoded each chunk, one per range.
    pub chunk_model_revisions: Vec<String>,
    /// SHA-256 of the stored vector, little-endian `f32`s in order.
    pub aggregate_digest: String,
    /// SHA-256 of the canonical policy record the document was encoded under.
    pub policy_digest: String,
    /// The vector generation the document was published into.
    pub index_generation: u64,
    /// Wall-clock milliseconds the encoding took, as measured.
    pub measured_cost_ms: u64,
}

impl EncodingReceipt {
    /// Every digest is 64 lowercase hex characters and every chunk has a range and a
    /// model revision.
    pub fn validate(&self) -> Result<(), String> {
        for (name, digest) in [
            ("document_digest", &self.document_digest),
            ("aggregate_digest", &self.aggregate_digest),
            ("policy_digest", &self.policy_digest),
        ] {
            Digest256::parse(digest).map_err(|error| format!("{name}: {error}"))?;
        }
        if self.token_ranges.len() != self.chunk_model_revisions.len() {
            return Err("every chunk range needs one model revision".to_string());
        }
        if self.token_ranges.iter().any(|[start, end]| start >= end) {
            return Err("a chunk range must be non-empty".to_string());
        }
        Ok(())
    }
}

/// The SHA-256 of `bytes` as 64 lowercase hex characters.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Digest256::sha256(bytes).to_hex()
}

/// A served `EncodeDocument` answer: the receipt and the one document vector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EncodedDocument {
    pub document_id: String,
    pub receipt: EncodingReceipt,
    pub vector: Vec<f32>,
}

/// A served `EncodedDocumentSearch` request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EncodedSearchRequest {
    pub query_embedding: Vec<f32>,
    pub k: u32,
    /// The policy digest to rank under. A digest with no vector generation under it
    /// refuses `ENCODE_POLICY_STALE` before ranking.
    pub policy_digest: String,
}

/// One ranked document of an encoded-document search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EncodedHit {
    pub document_id: String,
    pub score: f32,
    pub receipt: EncodingReceipt,
}

/// A served `EncodedDocumentSearch` answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EncodedSearchResult {
    pub hits: Vec<EncodedHit>,
    /// The policy digest the ranking ran under.
    pub policy_digest: String,
    /// The vector generation the ranking read.
    pub index_generation: u64,
}

/// MEDULLA-FEDERATED-QUERY-R039: why a ranked answer holds fewer than the `k` rows
/// asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ShortfallReason {
    /// Every eligible candidate was ranked and fewer than `k` exist.
    EligibleExhausted,
    /// Some eligible candidate holds no embedding, so it could not be ranked.
    MissingEmbedding,
    /// `k` exceeded the plan's result-row budget and was capped to it.
    BudgetExhausted,
}

/// MEDULLA-FEDERATED-QUERY-R039: the typed answer of a ranked step that could not
/// return `k` rows. The planner never returns fewer than `k` rows without one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct Shortfall {
    /// The `k` the plan asked for.
    pub requested: u64,
    /// The rows the answer holds.
    pub found: u64,
    /// MEDULLA-FEDERATED-QUERY-R039.1.4: the eligible candidates the caller may see that hold
    /// no embedding. 0 unless the reason is `missing_embedding`.
    pub missing: u64,
    /// Why the answer is short.
    pub reason: ShortfallReason,
}

/// MEDULLA-FEDERATED-QUERY-R039: the answer of a `UnifiedQuery` whose plan sets
/// `report_shortfall`: the ranked rows and, when fewer than `k` survive, the
/// [`Shortfall`] that names why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RankedRows {
    /// The ranked rows, in the plan's final order.
    pub rows: Vec<crate::unified_row::UnifiedRow>,
    /// The retrieval evidence of the request (MEDULLA-FEDERATED-QUERY-R040.1.5); absent
    /// when the request declared nothing the receipt reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<RetrievalReceipt>,
    /// Present when the answer holds fewer rows than the plan asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortfall: Option<Shortfall>,
}

/// MEDULLA-FEDERATED-QUERY-R040.1.5: what one request's hard constraints did. The binding
/// (digest and revision) is fixed when the constraints compile and stays identical across
/// replenishment and fusion; it holds ids and numbers only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TraceConstraint {
    /// SHA-256 of the canonical JSON of the declared constraints.
    pub constraint_digest: String,
    /// The pinned graph revision the constraints declared (`0`: no pin).
    pub graph_revision: u64,
    /// How many candidates the caller was authorized to see and the constraints excluded.
    pub authorized_exclusion_count: u64,
    /// One entry per declared predicate, entity predicates first, in declaration order.
    pub per_predicate: Vec<PredicateOutcome>,
}

/// MEDULLA-FEDERATED-QUERY-R040.1.5: the outcome of one declared predicate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PredicateOutcome {
    /// `entity[i]` or `relationship[i]`: the predicate's kind and declaration index.
    pub predicate_id: String,
    /// How many authorized candidates this predicate alone admitted.
    pub outcome: u64,
}

/// MEDULLA-FEDERATED-QUERY-R040.1.5: the evidence a ranked `UnifiedQuery` answer carries.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RetrievalReceipt {
    /// Present when the request declared hard constraints.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub constraint: Option<TraceConstraint>,
    /// Present exactly when the request carried `retrieval.modality`
    /// (MEDULLA-FEDERATED-QUERY-R039.1.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modality: Option<TraceModality>,
    /// Present exactly when the request carried `retrieval.topic`
    /// (MEDULLA-FEDERATED-QUERY-R040.2.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<TopicReceipt>,
    /// Present when a top-`k` vector rank ran (MEDULLA-FEDERATED-QUERY-R040.5.6): how many
    /// rows it visited and whether the visit bound held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ann: Option<TraceAnn>,
}

/// MEDULLA-FEDERATED-QUERY-R040.5.6: the visit evidence of one top-`k` vector rank. It holds
/// numbers and flags only.
///
/// The bound is `4 * result_rows + 64` rows visited ([`ann_visit_bound`]); a rank that visited
/// more reports `visit_bound_hit`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TraceAnn {
    /// Rows the rank visited: every eligible candidate of an exact scan, or the candidate
    /// window each widening round of the filtered walk asked of the index.
    pub examined: u64,
    /// Whether the index the walk read has been through compaction (the tombstones of its
    /// deletes are dropped), so its rows are the live ones only.
    pub compacted: bool,
    /// Whether `examined` exceeded [`ann_visit_bound`] of the rows the rank returned.
    pub visit_bound_hit: bool,
}

/// MEDULLA-FEDERATED-QUERY-R040.5: the most rows a top-`k` rank may visit to return
/// `result_rows`: `4 * result_rows + 64`.
pub fn ann_visit_bound(result_rows: u64) -> u64 {
    result_rows.saturating_mul(4).saturating_add(64)
}

/// MEDULLA-FEDERATED-QUERY-R040.2.5: the topic evidence of one ranked answer. It holds ids and
/// numbers only; every real number is an integer in millionths, rounded half away from zero.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TopicReceipt {
    /// The backend's stable id (`stored_centroid`).
    pub backend_id: String,
    /// The graph revision of the read snapshot the centroid nodes were read at.
    pub backend_revision: u64,
    /// The corpus revision the centroid nodes carry.
    pub centroid_generation: u64,
    /// `<id>|<dimensions>|<revision>` of the retriever space.
    pub space_tuple: String,
    /// The topics that took part, heaviest first, equal weights by topic id.
    pub responsibilities: Vec<TopicResponsibility>,
    /// One entry per row of the final answer, in final order.
    pub component_scores: Vec<TopicComponentScore>,
    /// The fusion policy the scores were computed under.
    pub fusion_policy: TopicFusionPolicy,
    /// The generation counter of the vector index the dense scores were read from.
    pub source_vector_generation: u64,
    /// MEDULLA-FEDERATED-QUERY-R040.2.7: one entry per row of the final answer and kept
    /// topic, in final order and then topic id ascending.
    pub assignments: Vec<TopicAssignmentTrace>,
}

/// MEDULLA-FEDERATED-QUERY-R040.2.7: one document's responsibility for one kept topic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TopicAssignmentTrace {
    pub candidate_id: String,
    pub topic_id: String,
    /// The document's `content_revision` the assignment was computed at.
    pub content_revision: u64,
    /// The responsibility times 1,000,000, rounded half away from zero.
    pub responsibility_micros: u32,
}

/// MEDULLA-FEDERATED-QUERY-R040.2.5: one topic's responsibility.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TopicResponsibility {
    pub topic_id: String,
    /// The topic weight times 1,000,000, within `[0, 1_000_000]`.
    pub weight_micros: u32,
}

/// MEDULLA-FEDERATED-QUERY-R040.2.5: the parts of one row's fused score, in millionths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TopicComponentScore {
    pub candidate_id: String,
    /// The min-max normalized dense similarity.
    pub dense_micros: i64,
    /// The summed responsibility-weighted centroid similarity.
    pub topic_micros: i64,
    /// `((1_000_000 - w) * dense + w * topic) / 1_000_000`, truncating.
    pub final_micros: i64,
}

/// MEDULLA-FEDERATED-QUERY-R040.2.5: the fusion policy of a topic receipt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TopicFusionPolicy {
    /// The constant `weighted_topic_dense`.
    pub name: String,
    /// `w` times 1,000,000.
    pub weight_micros: u32,
}

/// MEDULLA-FEDERATED-QUERY-R039.1.5: the multimodal evidence of one ranked answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TraceModality {
    /// `<query>-><target>` over the lowercase modality names (`text->image`).
    pub modality_direction: String,
    /// `EmbeddingSpaceRef.id` of the pinned space.
    pub space_id: String,
    /// The distinct encoder revisions of the calls, in first-call order.
    pub model_revisions: Vec<String>,
    /// The generation counter of the vector index the ranking read.
    pub index_generation: u64,
    /// The caller-visible shortfall; `None` when the answer holds `k` rows.
    pub authorized_shortfall_counts: Option<Shortfall>,
    /// One entry per call a registry encoder served for this request, in call order.
    pub encoding_calls: Vec<EncodingCall>,
}

/// MEDULLA-FEDERATED-QUERY-R039.1.5: one encoder call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EncodingCall {
    /// The encoder's registry id.
    pub model: String,
    /// The lowercase modality name it encoded.
    pub modality: String,
    /// SHA-256 (64 lowercase hex) of the exact bytes the encoder received.
    pub input_digest: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receipt() -> EncodingReceipt {
        EncodingReceipt {
            document_digest: sha256_hex(b"d"),
            token_ranges: vec![[0, 4], [2, 6]],
            position_mode: "local_reset".into(),
            chunk_model_revisions: vec!["m".into(), "m".into()],
            aggregate_digest: sha256_hex(b"a"),
            policy_digest: sha256_hex(b"p"),
            index_generation: 3,
            measured_cost_ms: 1,
        }
    }

    #[test]
    fn receipt_round_trips_and_refuses_invalid() {
        let good = receipt();
        good.validate().unwrap();
        let wire = serde_json::to_string(&good).unwrap();
        assert_eq!(
            serde_json::from_str::<EncodingReceipt>(&wire).unwrap(),
            good
        );
        let mut bad = receipt();
        bad.document_digest = "ABC".into();
        assert!(bad.validate().is_err());
        let mut short = receipt();
        short.chunk_model_revisions.pop();
        assert!(short.validate().is_err());
        let mut empty = receipt();
        empty.token_ranges[0] = [3, 3];
        assert!(empty.validate().is_err());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R040.2.6
    #[test]
    fn the_stale_corpus_detail_is_read_back_with_or_without_the_caller_context() {
        let bare = "the topic centroids describe corpus revision 7, the corpus is at 3";
        assert_eq!(
            ErrorDetail::from_refusal("TOPIC_CORPUS_STALE", bare),
            Some(ErrorDetail::TopicCorpusStale {
                topics: 7,
                current: 3
            })
        );
        // A classified refusal serves "{code}: {context}{detail}", so the served
        // detail carries the caller's context ahead of the refusal's own text.
        let served = format!("UnifiedQuery error: {bare}");
        assert_eq!(
            ErrorDetail::from_refusal("TOPIC_CORPUS_STALE", &served),
            Some(ErrorDetail::TopicCorpusStale {
                topics: 7,
                current: 3
            })
        );
        assert_eq!(
            ErrorDetail::from_refusal("TOPIC_SPACE_MISMATCH", &served),
            None
        );
    }
}

/// MEDULLA-FEDERATED-QUERY-R040.2.4: the structured detail of a refusal, tagged by the
/// refusal's code. The one mechanism for a refusal that carries numbers or ids a client
/// reads without parsing the refusal text; a future refusal that needs structure adds a
/// variant here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ErrorDetail {
    /// `TOPIC_CORPUS_STALE`: the two revisions of a stale topic corpus.
    #[serde(rename = "TOPIC_CORPUS_STALE")]
    TopicCorpusStale {
        /// The corpus revision the topic centroids describe.
        topics: u64,
        /// The corpus revision (the graph revision) the retriever read.
        current: u64,
    },
}

impl ErrorDetail {
    /// The structured detail of a refusal: `code` is the refusal's code and `detail` the
    /// text it formats after its code. `None` when the code carries no structure or the
    /// text is not the shape the refusal formats. The served detail may carry the
    /// caller's context ahead of the refusal's own text (a classified refusal keeps
    /// `"{code}: {context}{detail}"`), so the refusal's text is located within the
    /// detail, not required at its start.
    pub fn from_refusal(code: &str, detail: &str) -> Option<Self> {
        match code {
            "TOPIC_CORPUS_STALE" => {
                // The inverse of `the topic centroids describe corpus revision {topics},
                // the corpus is at {current}`.
                let marker = "the topic centroids describe corpus revision ";
                let rest = detail.split_once(marker)?.1;
                let (topics, current) = rest.split_once(", the corpus is at ")?;
                Some(Self::TopicCorpusStale {
                    topics: topics.parse().ok()?,
                    current: current.parse().ok()?,
                })
            }
            _ => None,
        }
    }
}
