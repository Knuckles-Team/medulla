//! Typed knowledge atoms with mandatory provenance (MEDULLA-INGEST-WORKER-R003.1).
//!
//! Decomposition, selection and storage are later rows (R003.2 to R003.6). The stored
//! shape of an atom (R003.3) is a node of type [`ATOM_NODE_TYPE`] named by
//! [`atom_node_id`], linked to its document node by an [`ATOM_OF`] edge; the served read
//! `AtomContext` answers an [`AtomContextResult`].

use serde::{Deserialize, Serialize};

/// The `type` property of a stored knowledge atom node.
pub const ATOM_NODE_TYPE: &str = "KnowledgeAtom";

/// The `relationship` of the edge from an atom node to its document node.
pub const ATOM_OF: &str = "atom_of";

/// The node id of the stored atom `atom_id`.
pub fn atom_node_id(atom_id: &str) -> String {
    format!("knowledge_atom:{atom_id}")
}

/// One atom the context read selected (MEDULLA-INGEST-WORKER-R003.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AtomContextAtom {
    pub atom_id: String,
    pub text: String,
    pub provenance_key: String,
    /// Set when the atom's text was derived from an image by a model
    /// (MEDULLA-INGEST-WORKER-R922.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived: Option<AtomDerived>,
}

/// How an atom's text was derived from an image, and by which model
/// (MEDULLA-INGEST-WORKER-R922.5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AtomDerived {
    /// `ocr` or `vision_description`.
    pub derivation: String,
    pub model_id: String,
}

/// The answer of `Method::AtomContext` (MEDULLA-INGEST-WORKER-R003.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AtomContextResult {
    pub atoms: Vec<AtomContextAtom>,
    pub atoms_selected: u64,
    pub tokens_used: u64,
}

/// The closed set of atom kinds. An unknown kind fails deserialization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AtomKind {
    Fact,
    Event,
    Preference,
    Procedure,
}

/// What a chunk held (MEDULLA-INGEST-WORKER-R920.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AtomChunkKind {
    Prose,
    List,
    Table,
    Figure,
    Code,
}

/// A context entry of a chunk: a table header row or a caption, by character span of the
/// document text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AtomContextSpan {
    /// `table_header` or `caption`.
    pub role: String,
    pub start_char: usize,
    pub end_char: usize,
}

/// The chunk an atom was cut from, so retrieval can cite it (MEDULLA-INGEST-WORKER-R920.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AtomChunk {
    pub ordinal: u32,
    pub kind: AtomChunkKind,
    pub heading_path: Vec<String>,
    pub context_spans: Vec<AtomContextSpan>,
}

/// One typed unit of knowledge decomposed from a document or interaction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct KnowledgeAtom {
    pub atom_id: String,
    pub kind: AtomKind,
    pub text: String,
    pub provenance_key: String,
    pub tenant: String,
    /// The chunk the atom was cut from; `None` for an atom of a source that has no chunks.
    #[serde(default)]
    pub chunk: Option<AtomChunk>,
    /// Set for an atom of derived text (MEDULLA-INGEST-WORKER-R922.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derived: Option<AtomDerived>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // spec: MEDULLA-INGEST-WORKER-R003.1
    #[test]
    fn atom_round_trips_and_rejects_unknown_kind() {
        let atom = KnowledgeAtom {
            atom_id: "atom-1".into(),
            kind: AtomKind::Procedure,
            text: "Restart the worker after upgrade.".into(),
            provenance_key: "doc:runbook#p3".into(),
            tenant: "t1".into(),
            chunk: None,
            derived: None,
        };
        let encoded = serde_json::to_value(&atom).unwrap();
        assert_eq!(encoded["kind"], "procedure");
        assert_eq!(
            serde_json::from_value::<KnowledgeAtom>(encoded.clone()).unwrap(),
            atom
        );
        for kind in ["fact", "event", "preference", "procedure"] {
            let mut value = encoded.clone();
            value["kind"] = json!(kind);
            assert!(serde_json::from_value::<KnowledgeAtom>(value).is_ok());
        }
        let mut unknown = encoded;
        unknown["kind"] = json!("opinion");
        assert!(serde_json::from_value::<KnowledgeAtom>(unknown).is_err());
    }
}
