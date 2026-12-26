//! Design skill sequences and design artifacts served as graph reads
//! (MEDULLA-MEDIA-VOCAB-R001.104).
//!
//! The design agent commits `SkillSequence` and `DesignArtifact` records through `SourceIngest`.
//! These types are the reads over them: the engine runs and selects nothing, it answers what is
//! stored, through the caller's row visibility.

use serde::{Deserialize, Serialize};

use medulla_method_contract::refusal_code::RefusalCode;

/// The ontology class of a stored skill sequence.
pub const SKILL_SEQUENCE_CLASS: &str = "SkillSequence";
/// The ontology class of a stored design artifact.
pub const DESIGN_ARTIFACT_CLASS: &str = "DesignArtifact";

/// A read whose record is absent, or not visible to the caller. Both read alike. Shared by the
/// explanation reads of `code_explanation`.
pub const NOT_FOUND: RefusalCode = RefusalCode::new("NOT_FOUND");

/// Every refusal code of the design reads.
pub const REFUSALS: &[RefusalCode] = &[NOT_FOUND, DESIGN_ARTIFACT_EXTERNAL_DEPENDENCY];

/// Longest id or reference a request carries, in bytes.
pub const MAX_REF_BYTES: usize = 256;

/// A stored artifact whose manifest lists an external dependency is not self-contained.
pub const DESIGN_ARTIFACT_EXTERNAL_DEPENDENCY: RefusalCode =
    RefusalCode::new("DESIGN_ARTIFACT_EXTERNAL_DEPENDENCY");

/// `Method::DesignSkillSequenceRead`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DesignSkillSequenceReadRequest {
    pub executor_id: String,
}

impl DesignSkillSequenceReadRequest {
    /// Refuse an empty or oversized id, `INVALID_ARGUMENT: ...`.
    pub fn validate(&self) -> Result<(), String> {
        if self.executor_id.is_empty() || self.executor_id.len() > MAX_REF_BYTES {
            return Err(format!(
                "INVALID_ARGUMENT: executor_id is 1 to {MAX_REF_BYTES} bytes"
            ));
        }
        Ok(())
    }
}

/// The answer of `Method::DesignSkillSequenceRead`: the latest stored sequence of the executor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DesignSkillSequenceAnswer {
    pub admitted_skill_sequence: Vec<String>,
    /// The revision of the stored record; 1 or more.
    pub revision: u64,
    /// The admission verdict the sequence was written under.
    pub admission_verdict_ref: String,
}

/// The manifest of a design artifact: every dependency it holds, and those it does not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DesignArtifactManifest {
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub external_dependencies: Vec<String>,
}

/// `Method::DesignArtifactRead`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DesignArtifactReadRequest {
    pub artifact_ref: String,
}

impl DesignArtifactReadRequest {
    /// Refuse an empty or oversized reference.
    pub fn validate(&self) -> Result<(), String> {
        if self.artifact_ref.is_empty() || self.artifact_ref.len() > MAX_REF_BYTES {
            return Err(format!(
                "INVALID_ARGUMENT: artifact_ref is 1 to {MAX_REF_BYTES} bytes"
            ));
        }
        Ok(())
    }
}

/// The answer of `Method::DesignArtifactRead`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DesignArtifactAnswer {
    pub artifact_ref: String,
    /// Every dependency of the self-contained artifact.
    pub manifest: DesignArtifactManifest,
    pub digest: String,
    pub execution_ref: String,
    pub skill_revision: String,
    pub source_revision: String,
}
