//! Competency checks of a proposed ontology over a sample extraction
//! (MEDULLA-INGEST-WORKER-R002.13).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The most questions one check carries.
pub const MAX_COMPETENCY_QUESTIONS: usize = 64;
/// The longest question text.
pub const MAX_QUESTION_TEXT_BYTES: usize = 2_048;
/// The longest SPARQL text of a question.
pub const MAX_QUESTION_SPARQL_BYTES: usize = 16 * 1024;
/// The most solutions a verdict holds.
pub const MAX_VERDICT_ROWS: usize = 50;

/// What a question expects of its answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "expect", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum CqExpect {
    /// At least one row.
    NonEmpty,
    /// At least `rows` rows.
    AtLeast { rows: u32 },
    /// Every listed binding set appears among the rows.
    Contains {
        bindings: Vec<BTreeMap<String, String>>,
    },
}

/// One competency question: its text, the query that answers it and what it expects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CompetencyQuestion {
    pub id: String,
    pub text: String,
    pub sparql: String,
    pub expect: CqExpect,
}

/// `Method::CompetencyCheck` body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CompetencyCheckRequest {
    pub proposal_id: String,
    pub sample_id: String,
    pub questions: Vec<CompetencyQuestion>,
}

impl CompetencyCheckRequest {
    /// 1 to 64 questions, each text at most 2,048 bytes and each query at most 16 KiB. A
    /// violation is `INVALID_ARGUMENT`.
    pub fn validate(&self) -> Result<(), String> {
        if self.proposal_id.trim().is_empty() || self.sample_id.trim().is_empty() {
            return Err("proposal_id and sample_id must not be blank".to_string());
        }
        if self.questions.is_empty() || self.questions.len() > MAX_COMPETENCY_QUESTIONS {
            return Err(format!(
                "a check holds 1 to {MAX_COMPETENCY_QUESTIONS} questions; this one holds {}",
                self.questions.len()
            ));
        }
        for question in &self.questions {
            if question.id.trim().is_empty() {
                return Err("a question id must not be blank".to_string());
            }
            if question.text.len() > MAX_QUESTION_TEXT_BYTES {
                return Err(format!(
                    "question {} text is longer than {MAX_QUESTION_TEXT_BYTES} bytes",
                    question.id
                ));
            }
            if question.sparql.len() > MAX_QUESTION_SPARQL_BYTES {
                return Err(format!(
                    "question {} query is longer than {MAX_QUESTION_SPARQL_BYTES} bytes",
                    question.id
                ));
            }
        }
        Ok(())
    }
}

/// One solution of a verdict: variable to the term's text.
pub type CqRow = BTreeMap<String, String>;

/// The typed verdict of one question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum CqVerdict {
    /// The query ran and met its expectation; `evidence` is the `provenance_key` of each fact
    /// behind a returned subject.
    Answered {
        rows: Vec<CqRow>,
        evidence: Vec<String>,
    },
    /// The proposal does not declare a term the query needs; the query did not run.
    Unanswerable { missing_terms: Vec<String> },
    /// The query ran and returned no row.
    Empty,
    /// The query returned rows that miss the expectation.
    ExpectationMissed { rows: Vec<CqRow> },
}

/// The verdict of one question with its proof: the executed query digest and the graph
/// version it read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CqResult {
    pub question_id: String,
    pub verdict: CqVerdict,
    /// Hex digest of the executed query; empty for an `Unanswerable` verdict.
    #[serde(default)]
    pub query_digest: String,
    pub graph_version: u64,
}

/// The answer of `Method::CompetencyCheck`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CompetencyCheckReport {
    pub proposal_id: String,
    pub sample_id: String,
    pub results: Vec<CqResult>,
}
