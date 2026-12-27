//! The markings of a row and what they withhold (MEDULLA-IDENTITY-R944).
//!
//! The parts every layer shares: what a row withholds from a reader that holds certain markings,
//! and how the copy of a graph made for that reader looks.

use std::collections::BTreeSet;

use medulla_graph_durable_tier::read_through::ReadThroughError;

use crate::graph::{GraphCore, GraphView};
use crate::rls::{
    required_markings, RequiredMarkings, MARKINGS_UNREADABLE_KEY, MISSING_MARKINGS_KEY,
    REDACTED_KEY,
};

/// Why the content of a row is withheld.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Withheld {
    /// The markings of the row that the request does not hold.
    Missing(BTreeSet<String>),
    /// The stored markings are not a list of names, so nobody holds them.
    Unreadable,
    /// The row is a piece of a document's text, and the document is not at hand to be asked.
    Document,
}

impl Withheld {
    /// What a reader gets in place of the content.
    pub fn notice(&self) -> Vec<u8> {
        let notice = match self {
            Self::Missing(names) => {
                serde_json::json!({ (REDACTED_KEY): true, (MISSING_MARKINGS_KEY): names })
            }
            Self::Unreadable => {
                serde_json::json!({ (REDACTED_KEY): true, (MARKINGS_UNREADABLE_KEY): true })
            }
            Self::Document => serde_json::json!({ (REDACTED_KEY): true }),
        };
        rmp_serde::to_vec_named(&notice).unwrap_or_default()
    }
}

/// The document a text piece was cut from: a property of the piece.
pub const PIECE_OF_KEY: &str = "piece_of";
/// The version of the document's text the piece was cut from: a property of the piece.
pub const PIECE_VERSION_KEY: &str = "piece_version";
/// The version of the text a document holds now: a property of the document.
pub const TEXT_VERSION_KEY: &str = "text_version";
/// The type of a text piece, and the property only a piece of a document has.
const PIECE_MARKS: (&str, &str) = ("KnowledgeAtom", "chunk");

/// A piece of the text of a document. An ingest stores it, and it says nothing of its own about
/// who may read it: only a request that reads the document in full, at the version the piece was
/// cut from, reads the piece. `System` is not exempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    document: Option<String>,
    version: Option<String>,
}

impl Piece {
    /// The id of the document.
    pub fn document_id(&self) -> Option<&str> {
        self.document.as_deref()
    }

    /// The version of the text the piece was cut from.
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    /// Whether the row `document` holds the version of the text the piece was cut from.
    pub fn is_current(&self, document: &[u8]) -> bool {
        let held = medulla_types::msgpack::decode_property_object(document).unwrap_or_default();
        self.version.is_some()
            && held.get(TEXT_VERSION_KEY).and_then(|v| v.as_str()) == self.version.as_deref()
            && piece_of(document).is_none()
    }
}

/// The document of the row `blob` when the row is a piece of a document's text. A row with an
/// owner was not stored by an ingest; the row rules decide it.
pub fn piece_of(blob: &[u8]) -> Option<Piece> {
    let (label, only) = PIECE_MARKS;
    if !blob.windows(label.len()).any(|at| at == label.as_bytes()) {
        return None;
    }
    let row = medulla_types::msgpack::decode_property_object(blob).ok()?;
    let text = |key: &str| {
        row.get(key)
            .and_then(|value| value.as_str())
            .map(str::to_owned)
    };
    let owned = row.contains_key("_owner_id") || row.contains_key("_owner");
    (!owned && text("type").as_deref() == Some(label) && row.contains_key(only)).then(|| Piece {
        document: text(PIECE_OF_KEY),
        version: text(PIECE_VERSION_KEY),
    })
}

/// What the row alone withholds from a reader that holds `held`; `None` when it reads the
/// content. A text piece is always withheld here: who has the graph asks its document.
pub fn withheld_by_markings(blob: &[u8], held: &BTreeSet<String>) -> Option<Withheld> {
    missing_markings(blob, held).or_else(|| piece_of(blob).map(|_| Withheld::Document))
}

/// What the markings of the row itself withhold from a reader that holds `held`.
pub fn missing_markings(blob: &[u8], held: &BTreeSet<String>) -> Option<Withheld> {
    match required_markings(blob) {
        RequiredMarkings::Unreadable => Some(Withheld::Unreadable),
        RequiredMarkings::Names(names) => {
            let missing: BTreeSet<String> = names.difference(held).cloned().collect();
            (!missing.is_empty()).then_some(Withheld::Missing(missing))
        }
    }
}

/// Whether the row `node_id`, or the document it is a piece of, asks for a marking of its reader.
/// An absent row does not; a piece whose document is unknown does. A failed read is an error.
pub fn is_marked(core: &GraphCore, node_id: &str) -> Result<bool, ReadThroughError> {
    let marked = |row: &[u8]| missing_markings(row, &BTreeSet::new()).is_some();
    let Some(row) = core.get_node_properties_checked(node_id)? else {
        return Ok(false);
    };
    if marked(&row) {
        return Ok(true);
    }
    let Some(piece) = piece_of(&row) else {
        return Ok(false);
    };
    match piece.document_id() {
        Some(document) => Ok(core
            .get_node_properties_checked(document)?
            .is_none_or(|document| marked(&document))),
        None => Ok(true),
    }
}

/// The keys of an edge that name the relation of its two ends and say when it holds. Without
/// the times an edge that has ended would count as one that holds.
const RELATION_KEYS: [&str; 7] = [
    "relationship",
    "type",
    "label",
    "valid_from",
    "valid_to",
    "tx_from",
    "tx_to",
];

/// Put the notice in place of the content of every row of `view` whose markings `held` lacks,
/// and take out every text piece whose document the view does not show in full.
pub fn withhold_marked_rows(view: &mut GraphView, held: &BTreeSet<String>) {
    let withheld: std::collections::BTreeMap<String, Withheld> = view
        .node_properties
        .iter()
        .filter_map(|(id, blob)| {
            missing_markings(blob, held).map(|withheld| (id.clone(), withheld))
        })
        .collect();
    let closed: BTreeSet<String> = view
        .node_properties
        .iter()
        .filter(|(_, blob)| {
            piece_of(blob).is_some_and(|piece| {
                !piece.document_id().is_some_and(|document| {
                    !withheld.contains_key(document)
                        && view
                            .node_properties
                            .get(document)
                            .is_some_and(|row| piece.is_current(row))
                })
            })
        })
        .map(|(id, _)| id.clone())
        .collect();
    if !closed.is_empty() {
        for id in &closed {
            if let Some(index) = view.node_map.remove(id) {
                view.graph.remove_node(index);
            }
            view.node_properties.remove(id);
        }
        view.edge_properties
            .retain(|(source, target), _| !closed.contains(source) && !closed.contains(target));
    }
    let notices = withheld
        .into_iter()
        .map(|(id, reason)| (id, std::sync::Arc::new(reason.notice())));
    put_notices(view, &notices.collect());
}

/// Put `withheld`, the notices by the ids of their rows, in place of the content of these rows.
pub(crate) fn put_notices(
    view: &mut GraphView,
    withheld: &std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
) {
    if withheld.is_empty() {
        return;
    }
    for (id, notice) in withheld {
        view.node_properties
            .insert(id.clone(), std::sync::Arc::clone(notice));
        #[cfg(feature = "security")]
        view.visibility_index.remove(id);
    }
    for ((source, target), edges) in &mut view.edge_properties {
        if withheld.contains_key(source) || withheld.contains_key(target) {
            for edge in edges.iter_mut() {
                *edge = std::sync::Arc::new(relation_only(edge));
            }
        }
    }
}

/// The properties of an edge without everything but the name of its relation and its times.
pub fn relation_only(edge: &[u8]) -> Vec<u8> {
    let kept: serde_json::Map<String, serde_json::Value> =
        medulla_types::msgpack::decode_property_object(edge)
            .unwrap_or_default()
            .into_iter()
            .filter(|(key, _)| RELATION_KEYS.contains(&key.as_str()))
            .collect();
    rmp_serde::to_vec_named(&kept).unwrap_or_default()
}
