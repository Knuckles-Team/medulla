//! The served explanation of one fact (MEDULLA-INGEST-WORKER-R921.7).
//!
//! A fact is asserted (it has a provenance node), entailed (a rule derived it) or a same-as link.
//! The answer carries its confidence, its proof tree and the source spans at every leaf.

use serde::{Deserialize, Serialize};

use crate::rdf_report::RuleProofNode;

/// Most excerpt bytes one source carries.
pub const MAX_EXCERPT_BYTES: usize = 512;
/// Smallest and largest `max_depth`.
pub const MAX_DEPTH_RANGE: (u32, u32) = (1, 16);

fn default_depth() -> u32 {
    8
}

/// One triple to explain. `object` is an IRI, or a literal when `datatype` is set.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ExplainFactRequest {
    /// The subject IRI.
    pub subject: String,
    /// The predicate IRI.
    pub predicate: String,
    /// The object IRI or lexical value.
    pub object: String,
    /// The proof depth, 1 to 16; default 8.
    #[serde(default = "default_depth")]
    pub max_depth: u32,
}

impl ExplainFactRequest {
    /// Refuse a blank term or a depth outside 1 to 16.
    pub fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("subject", &self.subject),
            ("predicate", &self.predicate),
            ("object", &self.object),
        ] {
            if value.trim().is_empty() {
                return Err(format!("{name} is blank"));
            }
        }
        if !(MAX_DEPTH_RANGE.0..=MAX_DEPTH_RANGE.1).contains(&self.max_depth) {
            return Err(format!(
                "max_depth {} is outside {} to {}",
                self.max_depth, MAX_DEPTH_RANGE.0, MAX_DEPTH_RANGE.1
            ));
        }
        Ok(())
    }
}

/// How a fact came to hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum FactStatus {
    /// Stored with a provenance node.
    Asserted,
    /// Derived by a rule.
    Entailed,
    /// An `owl:sameAs` link written by entity resolution.
    SameAsLink,
}

/// The source of one asserted fact: its claim, atom, document and span.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FactSource {
    /// The claim node id.
    pub claim_id: String,
    /// The atom provenance key.
    pub provenance_key: String,
    /// The document node id.
    pub document_id: String,
    /// The span as `start..end`.
    pub span: String,
    /// The span text, at most 512 bytes.
    pub excerpt: String,
    /// The extraction model.
    pub model_id: String,
    /// The ontology slice digest.
    pub slice_digest: String,
    /// Whether the text was derived (R922).
    pub derived: bool,
}

/// The evidence of a same-as link (MEDULLA-UNIFIED-DATA-PLANE-R030.7).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct LinkEvidence {
    /// The approval state.
    pub approval: String,
    /// The match probability.
    pub probability: f64,
    /// The features that scored it.
    pub features: Vec<String>,
    /// The candidate generators that proposed it.
    pub generators: Vec<String>,
    /// The decision log entry.
    pub decision_ref: String,
}

/// The answer to `ExplainFact`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FactExplanation {
    /// How the fact holds.
    pub status: FactStatus,
    /// The confidence of the fact.
    pub confidence: f64,
    /// The sources, at the leaves of the proof.
    pub sources: Vec<FactSource>,
    /// The proof tree, for an entailed fact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<RuleProofNode>,
    /// The link evidence, for a same-as link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkEvidence>,
}
