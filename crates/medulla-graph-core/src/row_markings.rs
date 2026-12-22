//! The markings of a row and what they withhold (MEDULLA-IDENTITY-R944).
//!
//! The parts every layer shares: what a row withholds from a reader that holds certain markings,
//! and how the copy of a graph made for that reader looks.

use std::collections::BTreeSet;

use crate::graph::GraphView;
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
        };
        rmp_serde::to_vec_named(&notice).unwrap_or_default()
    }
}

/// What the markings of a row withhold from a reader that holds `held`; `None` when it reads
/// the content.
pub fn withheld_by_markings(blob: &[u8], held: &BTreeSet<String>) -> Option<Withheld> {
    match required_markings(blob) {
        RequiredMarkings::Unreadable => Some(Withheld::Unreadable),
        RequiredMarkings::Names(names) => {
            let missing: BTreeSet<String> = names.difference(held).cloned().collect();
            (!missing.is_empty()).then_some(Withheld::Missing(missing))
        }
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

/// Put the notice in place of the content of every row of `view` whose markings `held` lacks.
pub fn withhold_marked_rows(view: &mut GraphView, held: &BTreeSet<String>) {
    let withheld: std::collections::BTreeMap<String, Withheld> = view
        .node_properties
        .iter()
        .filter_map(|(id, blob)| {
            withheld_by_markings(blob, held).map(|withheld| (id.clone(), withheld))
        })
        .collect();
    if withheld.is_empty() {
        return;
    }
    for (id, reason) in &withheld {
        view.node_properties
            .insert(id.clone(), std::sync::Arc::new(reason.notice()));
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
