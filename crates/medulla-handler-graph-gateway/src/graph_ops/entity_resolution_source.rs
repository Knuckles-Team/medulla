//! The gateway's candidate source for mention resolution (MEDULLA-UNIFIED-DATA-PLANE-R030.6).
//!
//! Three generators over the caller's held graph: blocking by `blocking_key` of the label among
//! nodes of a compatible class, the one hybrid ranking of `medulla_retrieval::candidate_rank`
//! over the label's words (the code `Discover` also calls), and the semantic index for a mention
//! that carries an embedding. The server assembly injects this as the
//! [`CandidateSource`] of `medulla-handler-ingest-repository`. Nothing here writes.

use std::collections::BTreeSet;

use medulla_graph_core::graph::GraphCore;
use medulla_handler_ingest_source::source_ingestion::entity_resolve::{
    union_candidates, CandidateSource, CandidateSourceFactory, GeneratedCandidates, HeldNode,
};
use medulla_index_types::entity_resolution::{blocking_key, CandidateGenerator, Mention};
use medulla_retrieval::candidate_rank::{node_text, rank_blended};

/// Whether a held node of class `held` can be the node of a mention of class `mention`: the
/// classes are equal, or one is a subclass of the other (the closure of
/// MEDULLA-INGEST-WORKER-R701.9, supplied by the caller).
pub type ClassCompatible<'a> = &'a dyn Fn(&str, &str) -> bool;

/// Candidates from the held graph of one caller.
pub struct GatewayCandidateSource<'a> {
    core: &'a GraphCore,
    class_compatible: ClassCompatible<'a>,
    /// The node ids the caller may match against; `None` allows every node. The tenant predicate
    /// applies inside each generator, not after it.
    allowed: Option<&'a BTreeSet<String>>,
}

impl<'a> GatewayCandidateSource<'a> {
    /// A source over `core`.
    pub fn new(
        core: &'a GraphCore,
        class_compatible: ClassCompatible<'a>,
        allowed: Option<&'a BTreeSet<String>>,
    ) -> Self {
        Self {
            core,
            class_compatible,
            allowed,
        }
    }

    fn permitted(&self, id: &str) -> bool {
        self.allowed.is_none_or(|allowed| allowed.contains(id))
    }

    fn blocking(&self, mention: &Mention, k: usize) -> Vec<String> {
        let key = blocking_key(&mention.label);
        let mut ids = self.core.node_ids();
        ids.sort();
        ids.into_iter()
            .filter(|id| self.permitted(id))
            .filter(|id| {
                let (name, _, class) = node_text(self.core, id);
                blocking_key(&name) == key && (self.class_compatible)(&class, &mention.class_iri)
            })
            .take(k)
            .collect()
    }

    fn full_text(&self, mention: &Mention, k: usize) -> Vec<String> {
        let words: Vec<String> = mention
            .label
            .split_whitespace()
            .map(str::to_string)
            .collect();
        rank_blended(self.core, &words, &[], k, self.allowed)
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    /// `None` when the semantic index cannot answer: it holds no vectors.
    fn vector(&self, embedding: &[f32], k: usize) -> Option<Vec<String>> {
        let store = self.core.semantic_store.read();
        if store.is_empty() {
            return None;
        }
        let hits = match self.allowed {
            Some(allowed) => {
                store.semantic_search_filtered(embedding, k, |id| allowed.contains(id))
            }
            None => store.semantic_search(embedding, k),
        };
        Some(hits.into_iter().map(|(id, _)| id).collect())
    }
}

impl CandidateSource for GatewayCandidateSource<'_> {
    fn candidates(&self, mention: &Mention, k: usize) -> GeneratedCandidates {
        let mut hits = vec![
            (CandidateGenerator::Blocking, self.blocking(mention, k)),
            (CandidateGenerator::FullText, self.full_text(mention, k)),
        ];
        let mut unavailable = Vec::new();
        if let Some(embedding) = mention.embedding.as_deref() {
            match self.vector(embedding, k) {
                Some(nodes) => hits.push((CandidateGenerator::Vector, nodes)),
                None => unavailable.push(CandidateGenerator::Vector),
            }
        }
        GeneratedCandidates {
            candidates: union_candidates(hits),
            unavailable,
        }
    }

    fn describe(&self, node_id: &str, mention: &Mention) -> Option<HeldNode> {
        let blob = self.core.get_node_properties(node_id)?;
        let object = medulla_types::msgpack::decode_property_object(&blob).unwrap_or_default();
        let (label, _, class) = node_text(self.core, node_id);
        let attributes = mention
            .attributes
            .keys()
            .filter_map(|property| {
                let value = object.get(property)?;
                let text = value
                    .as_str()
                    .map_or_else(|| value.to_string(), str::to_string);
                Some((property.clone(), text))
            })
            .collect();
        Some(HeldNode {
            label,
            class_compatible: (self.class_compatible)(&class, &mention.class_iri),
            attributes,
            embedding: None,
        })
    }
}

/// The factory the server assembly binds: a source over the core being admitted into. Class
/// compatibility is class equality until the ontology's subclass closure is supplied.
pub struct GatewayCandidateSourceFactory;

impl CandidateSourceFactory for GatewayCandidateSourceFactory {
    fn source<'a>(&self, core: &'a GraphCore) -> Box<dyn CandidateSource + 'a> {
        Box::new(GatewayCandidateSource::new(
            core,
            &|held: &str, wanted: &str| held == wanted,
            None,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn core_of(nodes: &[(&str, &str, &str)]) -> GraphCore {
        let core = GraphCore::new();
        for (id, name, class) in nodes {
            let props = serde_json::json!({"name": name, "type": class});
            core.add_node(
                (*id).to_string(),
                rmp_serde::to_vec_named(&props).expect("encodes"),
            );
        }
        core
    }

    fn mention(label: &str, class: &str, embedding: Option<Vec<f32>>) -> Mention {
        Mention {
            label: label.into(),
            class_iri: class.into(),
            attributes: BTreeMap::new(),
            embedding,
            source_connector: "documents".into(),
        }
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.6
    #[test]
    fn generators_union_by_node_and_degrade_without_a_vector_index() {
        let core = core_of(&[
            ("darcy", "Fitzwilliam Darcy", "Man"),
            ("lady-darcy", "Darcy Anne", "Woman"),
            ("bingley", "Charles Bingley", "Man"),
        ]);
        let same_or_person = |held: &str, wanted: &str| held == wanted || held == "Woman";
        let source = GatewayCandidateSource::new(&core, &same_or_person, None);

        // Blocking finds the node whose key and class match; full text also finds the
        // node that shares a word; each node appears once with the generators that found it.
        let found = source.candidates(&mention("Fitzwilliam Darcy", "Man", None), 5);
        let by_id: BTreeMap<&str, &BTreeSet<CandidateGenerator>> = found
            .candidates
            .iter()
            .map(|c| (c.node_id.as_str(), &c.generators))
            .collect();
        assert_eq!(
            by_id["darcy"],
            &BTreeSet::from([CandidateGenerator::Blocking, CandidateGenerator::FullText])
        );
        assert_eq!(
            by_id["lady-darcy"],
            &BTreeSet::from([CandidateGenerator::FullText])
        );
        assert!(!by_id.contains_key("bingley"));
        assert!(found.unavailable.is_empty(), "no embedding, no vector arm");

        // A mention with an embedding against an empty semantic index drops that generator
        // and keeps the others.
        let embedded = source.candidates(&mention("Fitzwilliam Darcy", "Man", Some(vec![1.0])), 5);
        assert_eq!(embedded.unavailable, vec![CandidateGenerator::Vector]);
        assert_eq!(embedded.candidates, found.candidates);

        // The tenant predicate applies inside each generator.
        let allowed: BTreeSet<String> = ["lady-darcy".to_string()].into();
        let narrow = GatewayCandidateSource::new(&core, &same_or_person, Some(&allowed));
        let only = narrow.candidates(&mention("Fitzwilliam Darcy", "Man", None), 5);
        let ids: Vec<&str> = only.candidates.iter().map(|c| c.node_id.as_str()).collect();
        assert_eq!(ids, vec!["lady-darcy"]);
    }
}
