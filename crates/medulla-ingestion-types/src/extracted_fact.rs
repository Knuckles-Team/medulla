//! Typed fact and claim extraction records (MEDULLA-INGEST-WORKER-R701.1).
//!
//! A fact always carries an evidence span; a fact that grounds to no ontology
//! class is held as a candidate claim. Grounding, direction repair and
//! deduplication are later rows (R701.2 onward).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The source span a fact or claim was read from. `end` is exclusive.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, try_from = "EvidenceSpanWire")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EvidenceSpan {
    pub source_ref: String,
    pub start: u64,
    pub end: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
struct EvidenceSpanWire {
    source_ref: String,
    start: u64,
    end: u64,
}

/// Why an evidence span is refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EvidenceSpanError {
    #[error("evidence span source_ref must not be blank")]
    BlankSource,
    #[error("evidence span must be non-empty (start < end)")]
    EmptySpan,
}

impl EvidenceSpan {
    pub fn new(
        source_ref: impl Into<String>,
        start: u64,
        end: u64,
    ) -> Result<Self, EvidenceSpanError> {
        let source_ref = source_ref.into();
        if source_ref.trim().is_empty() {
            return Err(EvidenceSpanError::BlankSource);
        }
        if start >= end {
            return Err(EvidenceSpanError::EmptySpan);
        }
        Ok(Self {
            source_ref,
            start,
            end,
        })
    }
}

impl TryFrom<EvidenceSpanWire> for EvidenceSpan {
    type Error = EvidenceSpanError;

    fn try_from(wire: EvidenceSpanWire) -> Result<Self, Self::Error> {
        Self::new(wire.source_ref, wire.start, wire.end)
    }
}

/// The outcome of grounding a fact against the compiled ontology.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum GroundingResult {
    Grounded {
        subject_class: String,
        property: String,
        object_class: String,
        /// True when subject and object were swapped to satisfy domain and range.
        direction_repaired: bool,
    },
    Ungrounded,
}

/// What an extracted fact's object is (MEDULLA-INGEST-WORKER-R921.1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ObjectKind {
    /// The object names an entity (the default).
    #[default]
    Entity,
    /// The object is a literal of the named XSD datatype.
    Literal { datatype: String },
}

impl ObjectKind {
    /// Whether this is the default entity kind, which is not written to the wire.
    pub fn is_entity(&self) -> bool {
        matches!(self, Self::Entity)
    }
}

/// An atomic fact read from prose. The evidence span is mandatory.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ExtractedFact {
    pub subject: String,
    pub predicate: String,
    pub object: String,
    pub evidence: EvidenceSpan,
    pub confidence: f64,
    /// The class the extractor typed the subject with (MEDULLA-INGEST-WORKER-R921.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject_class: Option<String>,
    /// The class the extractor typed an entity object with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_class: Option<String>,
    /// Whether the object is an entity or a typed literal.
    #[serde(default, skip_serializing_if = "ObjectKind::is_entity")]
    pub object_kind: ObjectKind,
}

/// A statement held as a claim: extracted, evidenced, but not admitted as a
/// grounded fact.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CandidateClaim {
    pub fact: ExtractedFact,
    pub grounding: GroundingResult,
}

/// How the engine admits the facts of a batch (MEDULLA-INGEST-WORKER-R921.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AdmissionMode {
    /// Ground against the compiled ontology and keep every fact as a claim
    /// (MEDULLA-INGEST-WORKER-R701).
    #[default]
    Grounded,
    /// Admit only the facts the admitted ontology's shapes and consistency check accept
    /// (MEDULLA-INGEST-WORKER-R921).
    Ontology,
}

/// The longest string an [`ExtractionProvenance`] field holds.
pub const MAX_PROVENANCE_FIELD_BYTES: usize = 256;

/// Which model read the facts of a batch and under which prompt and ontology slice
/// (MEDULLA-INGEST-WORKER-R921.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ExtractionProvenance {
    pub extractor: String,
    pub model_id: String,
    pub model_revision: String,
    /// 64 lowercase hex.
    pub prompt_digest: String,
    /// 64 lowercase hex: the `slice_digest` of the `OntologySlice` the prompt was built from.
    pub slice_digest: String,
}

/// Why an [`ExtractionProvenance`] is refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ExtractionProvenanceError {
    /// A field is blank.
    #[error("extraction provenance field `{0}` must not be blank")]
    Blank(&'static str),
    /// A field is longer than [`MAX_PROVENANCE_FIELD_BYTES`].
    #[error("extraction provenance field `{0}` is longer than {MAX_PROVENANCE_FIELD_BYTES} bytes")]
    TooLong(&'static str),
    /// A digest field is not 64 lowercase hex.
    #[error("extraction provenance field `{0}` must be 64 lowercase hex")]
    BadDigest(&'static str),
}

fn is_lower_hex_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl ExtractionProvenance {
    /// Every field non-blank and at most 256 bytes; both digests 64 lowercase hex.
    pub fn validate(&self) -> Result<(), ExtractionProvenanceError> {
        let fields = [
            ("extractor", &self.extractor),
            ("model_id", &self.model_id),
            ("model_revision", &self.model_revision),
            ("prompt_digest", &self.prompt_digest),
            ("slice_digest", &self.slice_digest),
        ];
        for (name, value) in fields {
            if value.trim().is_empty() {
                return Err(ExtractionProvenanceError::Blank(name));
            }
            if value.len() > MAX_PROVENANCE_FIELD_BYTES {
                return Err(ExtractionProvenanceError::TooLong(name));
            }
        }
        for (name, value) in [
            ("prompt_digest", &self.prompt_digest),
            ("slice_digest", &self.slice_digest),
        ] {
            if !is_lower_hex_digest(value) {
                return Err(ExtractionProvenanceError::BadDigest(name));
            }
        }
        Ok(())
    }
}

/// The staging graph a sample extraction lands in (MEDULLA-INGEST-WORKER-R002.14).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StagingTarget {
    pub sample_id: String,
    pub proposal_id: String,
}

impl StagingTarget {
    /// The graph the sample facts commit to: `sample:<16 hex of sample>:<16 hex of proposal>`
    /// (MEDULLA-INGEST-WORKER-R002.14).
    pub fn graph_name(&self) -> String {
        let head = |id: &str| id.chars().take(16).collect::<String>();
        format!(
            "sample:{}:{}",
            head(&self.sample_id),
            head(&self.proposal_id)
        )
    }
}

/// The payload of a `facts` source batch (MEDULLA-INGEST-WORKER-R701.3): the
/// prose facts the SDK extracted. The SDK decides prose or structured routing
/// and sends only prose facts. The batch-level fields travel in the `header` of the typed `facts`
/// extension body `{header, facts}` ([`FactBatchHeader`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FactBatch {
    #[serde(default)]
    pub facts: Vec<ExtractedFact>,
    /// How the facts are admitted (MEDULLA-INGEST-WORKER-R921.1).
    #[serde(default)]
    pub admission: AdmissionMode,
    /// The model that read the facts; required by [`AdmissionMode::Ontology`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<ExtractionProvenance>,
    /// The drain this batch belongs to (MEDULLA-INGEST-WORKER-R605.8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drain_id: Option<String>,
    /// A staging target: the facts commit to the staging graph of a sample extraction
    /// (MEDULLA-INGEST-WORKER-R002.14).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staging: Option<StagingTarget>,
}

/// The batch-level fields of a `facts` batch: the `header` of the typed `facts` extension body
/// (MEDULLA-INGEST-WORKER-R921.1). Every field defaults, so a body without a header is a
/// `Grounded` batch with no drain and no staging target.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FactBatchHeader {
    #[serde(default)]
    pub admission: AdmissionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<ExtractionProvenance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drain_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staging: Option<StagingTarget>,
}

impl FactBatch {
    /// The decoded batch: the header's fields and the facts that passed decoding.
    pub fn with_header(header: FactBatchHeader, facts: Vec<ExtractedFact>) -> Self {
        Self {
            facts,
            admission: header.admission,
            provenance: header.provenance,
            drain_id: header.drain_id,
            staging: header.staging,
        }
    }
}

/// One RDF triple on the wire, without a term model: the object is an IRI, or a literal of
/// `datatype` when that is set (MEDULLA-INGEST-WORKER-R921.1).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TripleWire {
    pub subject: String,
    pub predicate: String,
    pub object: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datatype: Option<String>,
}

/// Why a candidate was not admitted (MEDULLA-INGEST-WORKER-R921.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum RejectReason {
    /// A predicate or class the admitted ontology does not declare.
    OutOfOntology { term: String },
    /// A literal that does not parse as its datatype.
    DatatypeInvalid { datatype: String, value: String },
    /// The candidate would add a shape violation.
    ShapeViolation {
        shape: String,
        path: String,
        message: String,
    },
    /// The candidate would make the ontology inconsistent.
    Inconsistent { witness: String },
    /// The consistency check ran out of steps before a verdict.
    ReasoningBudget { steps: u64 },
    /// The candidate cannot be typed: no class is given and the property declares none.
    Ungrounded,
}

/// The longest `detail` a rejected candidate stores.
pub const MAX_REJECT_DETAIL_BYTES: usize = 1_024;

impl RejectReason {
    /// The stable code of the reason.
    pub fn code(&self) -> &'static str {
        match self {
            Self::OutOfOntology { .. } => "OUT_OF_ONTOLOGY",
            Self::DatatypeInvalid { .. } => "DATATYPE_INVALID",
            Self::ShapeViolation { .. } => "SHAPE_VIOLATION",
            Self::Inconsistent { .. } => "INCONSISTENT",
            Self::ReasoningBudget { .. } => "REASONING_BUDGET",
            Self::Ungrounded => "UNGROUNDED",
        }
    }

    /// The human detail of the reason, at most [`MAX_REJECT_DETAIL_BYTES`] bytes.
    pub fn detail(&self) -> String {
        let text = match self {
            Self::OutOfOntology { term } => {
                format!("the admitted ontology does not declare {term}")
            }
            Self::DatatypeInvalid { datatype, value } => {
                format!("`{value}` is not a valid {datatype}")
            }
            Self::ShapeViolation {
                shape,
                path,
                message,
            } => format!("shape {shape} at {path}: {message}"),
            Self::Inconsistent { witness } => {
                format!("the fact makes the ontology inconsistent at {witness}")
            }
            Self::ReasoningBudget { steps } => {
                format!("the consistency check needed more than {steps} steps")
            }
            Self::Ungrounded => "the fact names no class the ontology can type it with".to_string(),
        };
        truncate_utf8(text, MAX_REJECT_DETAIL_BYTES)
    }
}

fn truncate_utf8(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut cut = max;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
    }
    text
}

/// The verdict of one candidate of an `Ontology` batch (MEDULLA-INGEST-WORKER-R921.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum CandidateVerdict {
    /// The candidate's triples enter the graph.
    Admitted { triples: Vec<TripleWire> },
    /// The candidate is kept as a `RejectedCandidate` node and writes no triple.
    Rejected { reason: RejectReason },
}

/// The `type` property of a stored rejected candidate node.
pub const REJECTED_CANDIDATE_NODE_TYPE: &str = "RejectedCandidate";

/// The `type` property of the provenance node of an admitted triple.
pub const FACT_PROVENANCE_NODE_TYPE: &str = "FactProvenance";

/// The most per-unit entries a [`FactReport`] holds.
pub const MAX_FACT_REPORT_ENTRIES: usize = 1024;

/// What one fact of a `facts` batch did to the stored claims
/// (MEDULLA-INGEST-WORKER-R701.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum FactOutcome {
    /// No claim was stored under the claim id.
    Created,
    /// A claim was stored with a different unit hash: its confidence is combined.
    Updated,
    /// A claim was stored with the same unit hash: nothing is written.
    Unchanged,
    /// The fact carries no valid evidence span (MEDULLA-INGEST-WORKER-R701.4).
    Rejected,
}

/// The outcome of one fact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FactUnit {
    /// The claim node id; empty for a rejected fact.
    pub claim_id: String,
    /// The hex unit hash: SHA-256 framed under `eg/extracted-fact` over subject,
    /// predicate, object and evidence span; empty for a rejected fact.
    pub unit_hash: String,
    pub outcome: FactOutcome,
    /// The refusal text of a rejected fact; empty otherwise.
    #[serde(default)]
    pub detail: String,
}

/// The outcome of one chunk of a `facts` batch (MEDULLA-UNIFIED-DATA-PLANE-R651.7.7).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FactChunk {
    /// The chunk node the batch was read from.
    pub chunk_id: String,
    /// The hex SHA-256 of the chunk's stored text: the chunk digest.
    pub content_hash: String,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub updated: u64,
    #[serde(default)]
    pub unchanged: u64,
    #[serde(default)]
    pub rejected: u64,
    /// Facts of an earlier extraction of this chunk that this batch no longer states.
    #[serde(default)]
    pub superseded: u64,
}

/// Per-outcome counts of a `facts` batch, the links it created and up to
/// [`MAX_FACT_REPORT_ENTRIES`] per-unit entries (MEDULLA-INGEST-WORKER-R701.5,
/// R701.7). Observation evidence: not part of the receipt digest.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FactReport {
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub updated: u64,
    #[serde(default)]
    pub unchanged: u64,
    #[serde(default)]
    pub rejected: u64,
    /// `related_to` edges written between entities that share enough atoms
    /// (MEDULLA-INGEST-WORKER-R701.7).
    #[serde(default)]
    pub links: u64,
    #[serde(default)]
    pub entries: Vec<FactUnit>,
    /// The outcome of the chunk a batch with `source_chunk` was read from
    /// (MEDULLA-UNIFIED-DATA-PLANE-R651.7.7); empty without one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chunks: Vec<FactChunk>,
    /// What ontology admission did to the batch (MEDULLA-INGEST-WORKER-R921.8); empty for a
    /// `Grounded` batch.
    #[serde(default, skip_serializing_if = "AdmissionReport::is_empty")]
    pub admission: AdmissionReport,
    /// Facts not extracted because they were read from a document with markings
    /// (MEDULLA-IDENTITY-R944); left out when there are none.
    #[serde(default, skip_serializing_if = "no_facts")]
    pub marked_document: u64,
}

fn no_facts(count: &u64) -> bool {
    *count == 0
}

/// The admission outcomes of an `Ontology` batch (MEDULLA-INGEST-WORKER-R921.8).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AdmissionReport {
    /// Candidates admitted.
    #[serde(default)]
    pub admitted: u64,
    /// Candidates rejected, by [`RejectReason::code`].
    #[serde(default)]
    pub rejected: BTreeMap<String, u64>,
    /// Entailed triples of the batch's focus nodes after the refresh; `0` while pending.
    #[serde(default)]
    pub entailed: u64,
    /// True while the graph's entailments are `Stale`.
    #[serde(default)]
    pub entailments_pending: bool,
}

impl AdmissionReport {
    /// Whether nothing was admitted, rejected or entailed.
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    /// Count one rejected candidate under its reason code.
    pub fn reject(&mut self, reason: &RejectReason) {
        *self.rejected.entry(reason.code().to_string()).or_default() += 1;
    }
}

impl FactReport {
    /// Count one unit and keep its entry while the report has room.
    pub fn record(&mut self, unit: FactUnit) {
        match unit.outcome {
            FactOutcome::Created => self.created += 1,
            FactOutcome::Updated => self.updated += 1,
            FactOutcome::Unchanged => self.unchanged += 1,
            FactOutcome::Rejected => self.rejected += 1,
        }
        if self.entries.len() < MAX_FACT_REPORT_ENTRIES {
            self.entries.push(unit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn golden() -> serde_json::Value {
        json!({
            "fact": {
                "subject": "Ada Lovelace",
                "predicate": "wrote",
                "object": "Note G",
                "evidence": {"source_ref": "doc:ada", "start": 10, "end": 42},
                "confidence": 0.75
            },
            "grounding": {
                "status": "grounded",
                "subject_class": "Person",
                "property": "authorOf",
                "object_class": "Work",
                "direction_repaired": false
            }
        })
    }

    // spec: MEDULLA-INGEST-WORKER-R701.1
    #[test]
    fn golden_vector_round_trips_and_invalid_shapes_are_rejected() {
        let claim: CandidateClaim = serde_json::from_value(golden()).unwrap();
        assert_eq!(
            claim.fact.evidence,
            EvidenceSpan::new("doc:ada", 10, 42).unwrap()
        );
        assert_eq!(serde_json::to_value(&claim).unwrap(), golden());

        let ungrounded = CandidateClaim {
            grounding: GroundingResult::Ungrounded,
            ..claim.clone()
        };
        let encoded = serde_json::to_value(&ungrounded).unwrap();
        assert_eq!(encoded["grounding"], json!({"status": "ungrounded"}));
        assert_eq!(
            serde_json::from_value::<CandidateClaim>(encoded).unwrap(),
            ungrounded
        );

        // A fact without an evidence span is not representable.
        let mut no_span = golden();
        no_span["fact"].as_object_mut().unwrap().remove("evidence");
        assert!(serde_json::from_value::<CandidateClaim>(no_span).is_err());
        let mut empty_span = golden();
        empty_span["fact"]["evidence"]["end"] = json!(10);
        assert!(serde_json::from_value::<CandidateClaim>(empty_span).is_err());
        let mut blank_source = golden();
        blank_source["fact"]["evidence"]["source_ref"] = json!(" ");
        assert!(serde_json::from_value::<CandidateClaim>(blank_source).is_err());
        assert_eq!(
            EvidenceSpan::new("doc", 5, 5),
            Err(EvidenceSpanError::EmptySpan)
        );
    }

    fn provenance() -> serde_json::Value {
        json!({
            "extractor": "worker",
            "model_id": "model-a",
            "model_revision": "1",
            "prompt_digest": "a".repeat(64),
            "slice_digest": "b".repeat(64)
        })
    }

    // spec: MEDULLA-INGEST-WORKER-R921.1
    #[test]
    fn batch_header_vector_round_trips_and_fills_the_batch() {
        let vector = json!({
            "admission": "ontology",
            "provenance": provenance(),
            "drain_id": "drain-1",
            "staging": {"sample_id": "s1", "proposal_id": "p1"}
        });
        let header: FactBatchHeader = serde_json::from_value(vector.clone()).unwrap();
        assert_eq!(serde_json::to_value(&header).unwrap(), vector);
        // An empty header is the grounded batch of R701; an unknown field is refused.
        assert_eq!(
            serde_json::from_value::<FactBatchHeader>(json!({})).unwrap(),
            FactBatchHeader::default()
        );
        assert!(serde_json::from_value::<FactBatchHeader>(json!({"batch": {}})).is_err());
        let batch = FactBatch::with_header(header.clone(), Vec::new());
        assert_eq!(batch.admission, AdmissionMode::Ontology);
        assert_eq!(batch.drain_id.as_deref(), Some("drain-1"));
        assert_eq!(batch.staging, header.staging);
    }

    // spec: MEDULLA-INGEST-WORKER-R921.1
    #[test]
    fn ontology_batch_needs_provenance_and_verdicts_round_trip() {
        // A batch without the new fields is the grounded batch of R701.
        let plain: FactBatch = serde_json::from_value(json!({"facts": []})).unwrap();
        assert_eq!(plain.admission, AdmissionMode::Grounded);
        assert!(plain.provenance.is_none() && plain.drain_id.is_none() && plain.staging.is_none());
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            json!({"facts": [], "admission": "grounded"})
        );

        let batch: FactBatch = serde_json::from_value(json!({
            "facts": [],
            "admission": "ontology",
            "provenance": provenance(),
            "drain_id": "drain-1",
            "staging": {"sample_id": "s".repeat(20), "proposal_id": "p1"}
        }))
        .unwrap();
        assert_eq!(batch.admission, AdmissionMode::Ontology);
        batch.provenance.as_ref().unwrap().validate().unwrap();
        assert_eq!(
            serde_json::from_value::<FactBatch>(serde_json::to_value(&batch).unwrap()).unwrap(),
            batch
        );
        assert_eq!(
            batch.staging.unwrap().graph_name(),
            format!("sample:{}:p1", "s".repeat(16))
        );

        // A blank field, a long field and a malformed digest are each refused.
        let mut blank: ExtractionProvenance = serde_json::from_value(provenance()).unwrap();
        blank.model_id = "  ".into();
        assert_eq!(
            blank.validate(),
            Err(ExtractionProvenanceError::Blank("model_id"))
        );
        let mut long: ExtractionProvenance = serde_json::from_value(provenance()).unwrap();
        long.extractor = "x".repeat(257);
        assert_eq!(
            long.validate(),
            Err(ExtractionProvenanceError::TooLong("extractor"))
        );
        let mut upper: ExtractionProvenance = serde_json::from_value(provenance()).unwrap();
        upper.slice_digest = "B".repeat(64);
        assert_eq!(
            upper.validate(),
            Err(ExtractionProvenanceError::BadDigest("slice_digest"))
        );

        // The new fact fields default and round trip.
        let fact: ExtractedFact = serde_json::from_value(json!({
            "subject": "Ada", "predicate": "birthDate", "object": "1815-12-10",
            "evidence": {"source_ref": "doc:ada", "start": 0, "end": 10},
            "confidence": 0.9,
            "subject_class": "Person",
            "object_kind": {"kind": "literal", "datatype": "xsd:date"}
        }))
        .unwrap();
        assert_eq!(fact.subject_class.as_deref(), Some("Person"));
        assert_eq!(
            fact.object_kind,
            ObjectKind::Literal {
                datatype: "xsd:date".into()
            }
        );
        assert_eq!(
            serde_json::from_value::<ExtractedFact>(serde_json::to_value(&fact).unwrap()).unwrap(),
            fact
        );

        // Verdicts round trip and each reason has its stable code.
        let admitted = CandidateVerdict::Admitted {
            triples: vec![TripleWire {
                subject: "http://example.org/a".into(),
                predicate: "http://example.org/p".into(),
                object: "1".into(),
                datatype: Some("http://www.w3.org/2001/XMLSchema#integer".into()),
            }],
        };
        let reasons = [
            (
                RejectReason::OutOfOntology {
                    term: "likes".into(),
                },
                "OUT_OF_ONTOLOGY",
            ),
            (
                RejectReason::DatatypeInvalid {
                    datatype: "xsd:date".into(),
                    value: "soon".into(),
                },
                "DATATYPE_INVALID",
            ),
            (
                RejectReason::ShapeViolation {
                    shape: "s".into(),
                    path: "p".into(),
                    message: "m".into(),
                },
                "SHAPE_VIOLATION",
            ),
            (
                RejectReason::Inconsistent {
                    witness: "w".into(),
                },
                "INCONSISTENT",
            ),
            (
                RejectReason::ReasoningBudget { steps: 9 },
                "REASONING_BUDGET",
            ),
            (RejectReason::Ungrounded, "UNGROUNDED"),
        ];
        let mut verdicts = vec![admitted];
        for (reason, code) in reasons {
            assert_eq!(reason.code(), code);
            assert!(reason.detail().len() <= MAX_REJECT_DETAIL_BYTES);
            verdicts.push(CandidateVerdict::Rejected { reason });
        }
        for verdict in verdicts {
            let wire = serde_json::to_value(&verdict).unwrap();
            assert_eq!(
                serde_json::from_value::<CandidateVerdict>(wire).unwrap(),
                verdict
            );
        }
        let long_value = RejectReason::DatatypeInvalid {
            datatype: "d".into(),
            value: "é".repeat(2_000),
        };
        assert!(long_value.detail().len() <= MAX_REJECT_DETAIL_BYTES);

        // The admission report counts by reason code and is absent from a grounded report.
        let mut report = FactReport::default();
        assert_eq!(
            serde_json::to_value(&report).unwrap().get("admission"),
            None
        );
        report.admission.reject(&RejectReason::Ungrounded);
        report.admission.reject(&RejectReason::Ungrounded);
        assert_eq!(report.admission.rejected["UNGROUNDED"], 2);
    }
}
