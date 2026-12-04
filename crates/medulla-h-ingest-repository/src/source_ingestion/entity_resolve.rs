//! The ports of mention resolution (MEDULLA-UNIFIED-DATA-PLANE-R030.6).
//!
//! Resolution of an extracted mention needs candidates from the held graph, which the gateway
//! ranks, and scoring and link writing, which the decide and query crates own. This crate sits
//! below all of them, so it declares what it needs as traits and the server assembly injects
//! the implementations. `resolve_mentions` and `apply_resolution` take these ports and never
//! name a handler crate.

use std::collections::BTreeSet;

use medulla_index_types::entity_resolution::{CandidateGenerator, Mention};

/// One held node a generator offered for a mention, with every generator that offered it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedCandidate {
    /// The held node's id.
    pub node_id: String,
    /// The generators that found it.
    pub generators: BTreeSet<CandidateGenerator>,
}

/// What the generators found for one mention.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GeneratedCandidates {
    /// The union of the generators' nodes, one entry per node id, in node id order.
    pub candidates: Vec<GeneratedCandidate>,
    /// Generators that could not run, such as an unavailable semantic index. Resolution goes on
    /// with the others (MEDULLA-UNIFIED-DATA-PLANE-R030.10).
    pub unavailable: Vec<CandidateGenerator>,
}

/// The candidate generators of resolution: blocking, full text and vectors over the held graph.
pub trait CandidateSource {
    /// The top `k` nodes of each generator for `mention`, unioned and deduped by node id.
    fn candidates(&self, mention: &Mention, k: usize) -> GeneratedCandidates;
}

/// Merge per-generator hits into one candidate per node id, in node id order.
pub fn union_candidates(
    hits: impl IntoIterator<Item = (CandidateGenerator, Vec<String>)>,
) -> Vec<GeneratedCandidate> {
    let mut by_node: std::collections::BTreeMap<String, BTreeSet<CandidateGenerator>> =
        std::collections::BTreeMap::new();
    for (generator, nodes) in hits {
        for node in nodes {
            by_node.entry(node).or_default().insert(generator);
        }
    }
    by_node
        .into_iter()
        .map(|(node_id, generators)| GeneratedCandidate {
            node_id,
            generators,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.6
    #[test]
    fn union_dedupes_by_node_and_keeps_every_generator() {
        let merged = union_candidates([
            (CandidateGenerator::Blocking, vec!["b".into(), "a".into()]),
            (CandidateGenerator::FullText, vec!["a".into(), "c".into()]),
            (CandidateGenerator::Vector, vec!["a".into()]),
        ]);
        let ids: Vec<&str> = merged.iter().map(|c| c.node_id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b", "c"]);
        assert_eq!(merged[0].generators.len(), 3);
        assert_eq!(merged[1].generators.len(), 1);
    }
}
