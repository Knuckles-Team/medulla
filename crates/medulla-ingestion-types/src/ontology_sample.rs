//! The stratified document sample of ontology induction (MEDULLA-INGEST-WORKER-R002.11).
//!
//! The SDK worker induces an ontology proposal from a sample of the tenant's documents. The
//! sample is a choice, so the engine makes it: a deterministic function of the request and the
//! documents in scope, so the worker holds no sampling rule.

use serde::{Deserialize, Serialize};

/// The default `max_documents`.
pub const DEFAULT_SAMPLE_DOCUMENTS: u32 = 20;
/// The default `max_units`.
pub const DEFAULT_SAMPLE_UNITS: u32 = 200;
/// The most documents a sample draws.
pub const MAX_SAMPLE_DOCUMENTS: u32 = 200;
/// The most text units a sample holds.
pub const MAX_SAMPLE_UNITS: u32 = 2_000;
/// The most document ids a scope names.
pub const MAX_SCOPE_DOCUMENTS: usize = 10_000;

fn default_documents() -> u32 {
    DEFAULT_SAMPLE_DOCUMENTS
}

fn default_units() -> u32 {
    DEFAULT_SAMPLE_UNITS
}

/// Which documents a sample draws from: a container subtree, or an explicit list. Exactly one
/// of the two is set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SampleScope {
    #[serde(default)]
    pub container_id: Option<String>,
    #[serde(default)]
    pub document_ids: Vec<String>,
}

/// `Method::OntologySample` body (MEDULLA-INGEST-WORKER-R002.11).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OntologySampleRequest {
    pub scope: SampleScope,
    #[serde(default = "default_documents")]
    pub max_documents: u32,
    #[serde(default = "default_units")]
    pub max_units: u32,
    #[serde(default)]
    pub seed: u64,
}

impl OntologySampleRequest {
    /// Exactly one scope form, at most 10,000 ids, `max_documents` 1 to 200, `max_units` 1 to
    /// 2,000. A violation is `INVALID_ARGUMENT`.
    pub fn validate(&self) -> Result<(), String> {
        let by_container = self
            .scope
            .container_id
            .as_deref()
            .is_some_and(|id| !id.trim().is_empty());
        let by_list = !self.scope.document_ids.is_empty();
        if by_container == by_list {
            return Err("scope names exactly one of container_id and document_ids".to_string());
        }
        if self.scope.document_ids.len() > MAX_SCOPE_DOCUMENTS {
            return Err(format!(
                "scope names more than {MAX_SCOPE_DOCUMENTS} document ids"
            ));
        }
        if !(1..=MAX_SAMPLE_DOCUMENTS).contains(&self.max_documents) {
            return Err(format!(
                "max_documents {} is outside 1 to {MAX_SAMPLE_DOCUMENTS}",
                self.max_documents
            ));
        }
        if !(1..=MAX_SAMPLE_UNITS).contains(&self.max_units) {
            return Err(format!(
                "max_units {} is outside 1 to {MAX_SAMPLE_UNITS}",
                self.max_units
            ));
        }
        Ok(())
    }

    /// The canonical bytes of the request: the input of the sample id.
    pub fn canonical(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
}

/// One text unit of a sample: an atom with its provenance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SampleUnit {
    pub document_id: String,
    pub atom_id: String,
    pub provenance_key: String,
    pub text: String,
}

/// One `(media_type, container_id)` stratum of the scope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SampleStratum {
    pub media_type: String,
    pub container_id: String,
    /// The documents of the scope in this stratum.
    pub documents: u32,
    /// The documents the sample drew from it.
    pub chosen: u32,
}

/// The answer of `Method::OntologySample`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OntologySample {
    pub sample_id: String,
    pub units: Vec<SampleUnit>,
    pub strata: Vec<SampleStratum>,
}

/// The node id of the stored sample.
pub fn sample_node_id(sample_id: &str) -> String {
    format!("ontology_sample:{sample_id}")
}
