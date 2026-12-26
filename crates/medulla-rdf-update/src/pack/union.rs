//! The union of a pack's ontology (or shapes) files, with every file's blank
//! nodes kept to that file (rule G15).
//!
//! Concatenating Turtle text would merge `_:b0` of one file with `_:b0` of
//! another -- two unrelated anonymous shapes silently becoming one -- and let
//! one file's `@prefix` rebind another's. Each file is therefore parsed on its
//! own, its blank nodes are renamed into a file-local namespace, and the union
//! is the concatenation of those triples, also rendered as N-Triples for the
//! validators that take text.

use oxrdf::{BlankNode, NamedOrBlankNode, Term, Triple};

/// A parsed union and its N-Triples rendering.
pub struct RdfUnion {
    pub triples: Vec<Triple>,
    pub ntriples: String,
}

/// Parse every document on its own and union them with file-scoped blank
/// nodes. `Err` carries the index of the first document that does not parse.
pub fn scoped_union(documents: &[String]) -> Result<RdfUnion, usize> {
    let mut union = RdfUnion {
        triples: Vec::new(),
        ntriples: String::new(),
    };
    for (file, document) in documents.iter().enumerate() {
        // This union owns the existing deterministic file-local namespace.
        let parsed = medulla_rdf::mapping::parsing::parse_turtle_for_composition(document)
            .map_err(|_| file)?;
        for triple in parsed {
            let triple = scope_triple(triple, file);
            union.ntriples.push_str(&triple.to_string());
            union.ntriples.push_str(" .\n");
            union.triples.push(triple);
        }
    }
    Ok(union)
}

/// Partition `triples` into slices of at most `max_triples` triples each, by subject. A slice
/// is closed under every reference a shape can follow: two subjects stay in one slice whenever
/// one names the other as an object (the weakly connected components of the subject graph),
/// so a constraint on a focus node sees the same triples it sees in the whole union. Components
/// are packed in order of first appearance, so the slicing is deterministic. A component with
/// more than `max_triples` triples is its own slice, over the bound; the caller refuses it.
pub fn subject_slices(triples: &[Triple], max_triples: usize) -> Vec<RdfUnion> {
    use std::collections::BTreeMap;

    fn find(parent: &mut [usize], mut node: usize) -> usize {
        while parent[node] != node {
            parent[node] = parent[parent[node]];
            node = parent[node];
        }
        node
    }

    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    for triple in triples {
        let next = ids.len();
        ids.entry(triple.subject.to_string()).or_insert(next);
    }
    let mut parent: Vec<usize> = (0..ids.len()).collect();
    for triple in triples {
        let object = match &triple.object {
            Term::NamedNode(node) => node.to_string(),
            Term::BlankNode(node) => node.to_string(),
            _ => continue,
        };
        if let Some(&target) = ids.get(&object) {
            let source = ids[&triple.subject.to_string()];
            let (a, b) = (find(&mut parent, source), find(&mut parent, target));
            if a != b {
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut components: Vec<Vec<usize>> = Vec::new();
    let mut component_of: BTreeMap<usize, usize> = BTreeMap::new();
    for (index, triple) in triples.iter().enumerate() {
        let root = find(&mut parent, ids[&triple.subject.to_string()]);
        let slot = *component_of.entry(root).or_insert_with(|| {
            components.push(Vec::new());
            components.len() - 1
        });
        components[slot].push(index);
    }
    let mut slices: Vec<RdfUnion> = Vec::new();
    for members in components {
        let fits = slices
            .last()
            .is_some_and(|slice| slice.triples.len() + members.len() <= max_triples);
        if !fits {
            slices.push(RdfUnion {
                triples: Vec::new(),
                ntriples: String::new(),
            });
        }
        let slice = slices.last_mut().expect("a slice was just pushed");
        for index in members {
            slice.ntriples.push_str(&triples[index].to_string());
            slice.ntriples.push_str(" .\n");
            slice.triples.push(triples[index].clone());
        }
    }
    slices
}

fn scope_triple(mut triple: Triple, file: usize) -> Triple {
    if let NamedOrBlankNode::BlankNode(node) = &triple.subject {
        triple.subject = scoped(node, file).into();
    }
    if let Term::BlankNode(node) = &triple.object {
        triple.object = scoped(node, file).into();
    }
    triple
}

fn scoped(node: &BlankNode, file: usize) -> BlankNode {
    BlankNode::new_unchecked(format!("f{file}x{}", node.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_blank_label_in_two_files_stays_two_nodes() {
        let doc = "_:b0 <urn:p> <urn:o> .".to_string();
        let union = scoped_union(&[doc.clone(), doc]).unwrap();
        assert_eq!(union.triples.len(), 2);
        assert_ne!(union.triples[0].subject, union.triples[1].subject);
        let reparsed = medulla_rdf::mapping::parsing::parse_turtle(&union.ntriples).unwrap();
        assert_eq!(reparsed.len(), 2);
    }

    #[test]
    fn a_file_that_does_not_parse_is_named_by_index() {
        let good = "<urn:s> <urn:p> <urn:o> .".to_string();
        let bad = "not turtle".to_string();
        assert_eq!(scoped_union(&[good, bad]).err(), Some(1));
    }

    #[test]
    fn slices_keep_referenced_subjects_together_and_respect_the_bound() {
        let doc = "<urn:a> <urn:p> <urn:b> . <urn:b> <urn:q> \"x\" . <urn:c> <urn:q> \"y\" . <urn:d> <urn:q> \"z\" .".to_string();
        let union = scoped_union(&[doc]).unwrap();
        let slices = subject_slices(&union.triples, 3);
        assert_eq!(slices.len(), 2);
        assert_eq!(slices[0].triples.len(), 3);
        assert_eq!(slices[1].triples.len(), 1);
        let total: usize = slices.iter().map(|s| s.triples.len()).sum();
        assert_eq!(total, union.triples.len());
        let over = subject_slices(&union.triples, 1);
        assert!(over.iter().any(|s| s.triples.len() == 2));
    }
}
