//! Code explanations served as graph reads (MEDULLA-MEDIA-VOCAB-R001.103).
//!
//! An authorized writer commits `CodeExplanation` and `CodeExplanationNote` records through
//! `SourceIngest`; the engine generates nothing. A record is keyed by
//! `(query_digest, repository_revision)`.

use serde::{Deserialize, Serialize};

use crate::refusal_code::RefusalCode;

pub use crate::design_read::NOT_FOUND;

/// The ontology class of a stored explanation.
pub const CODE_EXPLANATION_CLASS: &str = "CodeExplanation";
/// The ontology class of a stored execution note.
pub const CODE_EXPLANATION_NOTE_CLASS: &str = "CodeExplanationNote";

/// The stored record for the digest is at another repository revision than the request.
pub const STALE_REVISION: RefusalCode = RefusalCode::new("STALE_REVISION");

/// The codes this family declares itself; `NOT_FOUND` is declared once, by the design reads.
pub const REFUSALS: &[RefusalCode] = &[STALE_REVISION];

/// Default and ceiling of a notes page.
pub const NOTES_DEFAULT_LIMIT: u32 = 100;
pub const NOTES_MAX_LIMIT: u32 = 200;
/// Longest key part a request carries, in bytes.
pub const MAX_KEY_BYTES: usize = 1024;

/// The key of one stored explanation: the question it answers and the revision it answers at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CodeExplanationKey {
    pub query_digest: String,
    pub repository_revision: String,
}

impl CodeExplanationKey {
    /// Refuse an empty or oversized key part, `INVALID_ARGUMENT: ...`.
    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("query_digest", &self.query_digest),
            ("repository_revision", &self.repository_revision),
        ] {
            if value.is_empty() || value.len() > MAX_KEY_BYTES {
                return Err(format!(
                    "INVALID_ARGUMENT: {name} is 1 to {MAX_KEY_BYTES} bytes"
                ));
            }
        }
        Ok(())
    }
}

/// `Method::CodeExplanationRead`.
pub type CodeExplanationReadRequest = CodeExplanationKey;

/// `Method::CodeExplanationNotes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CodeExplanationNotesRequest {
    pub query_digest: String,
    /// Only notes with a sequence above this one; 0 reads from the first.
    #[serde(default)]
    pub after_sequence: u64,
    /// 1 to [`NOTES_MAX_LIMIT`]; with none, [`NOTES_DEFAULT_LIMIT`].
    #[serde(default)]
    pub limit: Option<u32>,
}

impl CodeExplanationNotesRequest {
    /// Refuse a bad digest or a limit outside its range.
    pub fn validate(&self) -> Result<(), String> {
        if self.query_digest.is_empty() || self.query_digest.len() > MAX_KEY_BYTES {
            return Err(format!(
                "INVALID_ARGUMENT: query_digest is 1 to {MAX_KEY_BYTES} bytes"
            ));
        }
        if let Some(limit) = self.limit {
            if limit == 0 || limit > NOTES_MAX_LIMIT {
                return Err(format!(
                    "INVALID_ARGUMENT: limit is 1 to {NOTES_MAX_LIMIT}"
                ));
            }
        }
        Ok(())
    }
}

/// The file span one step reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct SourceSpan {
    /// The node id of the file the span lies in.
    pub file_ref: String,
    pub start_line: u32,
    pub end_line: u32,
    pub source_revision: String,
}

/// The span of a step: the span, or the string `"denied"` when the caller may not read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(untagged)]
pub enum StepSpan {
    Span(SourceSpan),
    Denied(DeniedMarker),
}

/// The one string a denied span serializes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DeniedMarker {
    #[serde(rename = "denied")]
    Denied,
}

/// One step of an explanation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ExplanationStep {
    pub step_index: u32,
    pub title: String,
    pub source_span: StepSpan,
}

/// The self-contained artifact of an explanation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ExplanationArtifact {
    /// A blob reference.
    pub artifact_ref: String,
    pub digest: String,
    /// Every dependency of the artifact.
    pub manifest: Vec<String>,
}

/// The first and last sequence of the stored notes; both 0 when there are none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct NoteSequence {
    pub first: u64,
    pub last: u64,
}

/// The answer of `Method::CodeExplanationRead`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CodeExplanationAnswer {
    pub query_digest: String,
    pub repository_revision: String,
    pub steps: Vec<ExplanationStep>,
    pub artifact: ExplanationArtifact,
    pub note_sequence: NoteSequence,
}

/// One execution note; never model reasoning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ExplanationNote {
    pub sequence: u64,
    /// The sequence of the note this one corrects, when it does.
    pub correction_of: Option<u64>,
    pub text: String,
    pub provenance_ref: String,
}

/// The answer of `Method::CodeExplanationNotes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct CodeExplanationNotesAnswer {
    pub notes: Vec<ExplanationNote>,
    /// The sequence to pass as `after_sequence` for the next page; absent on the last page.
    pub next_sequence: Option<u64>,
}
