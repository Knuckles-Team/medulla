//! The class and property tree of the core as part of a default graph
//! (MEDULLA-FEDERATED-QUERY-R767).
//!
//! The statements are read from the vocabulary of the program and never from a graph: nobody can
//! write, delete or replace them, and no copy, export or count of a graph has them. They answer a
//! pattern or a path that names one of the four predicates below. A pattern whose predicate is a
//! variable reads what the graph itself states.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use oxrdf::{NamedOrBlankNode, Term};

use super::{source, Ctx};
use medulla_graph_core::graph::GraphView;

const PREDICATES: [&str; 4] = [
    "http://www.w3.org/2000/01/rdf-schema#subClassOf",
    "http://www.w3.org/2000/01/rdf-schema#subPropertyOf",
    "http://www.w3.org/2002/07/owl#equivalentClass",
    "http://www.w3.org/2002/07/owl#equivalentProperty",
];

/// A statement between two named terms, each as the key of a node.
type Pair = (String, String);

/// The asserted statements of the core by predicate, each once.
static TREE: LazyLock<HashMap<&'static str, Vec<Pair>>> = LazyLock::new(|| {
    let sources = medulla_graph_schema_sources::GraphSchemaSources::default();
    let mut seen: HashSet<(&'static str, Pair)> = HashSet::new();
    let mut tree: HashMap<&'static str, Vec<Pair>> = HashMap::new();
    for (_, document) in sources.ontologies() {
        // No release has a vocabulary that does not parse: a test below reads each of them.
        let triples = crate::mapping::parse_turtle(document).unwrap_or_default();
        for triple in triples {
            let Some(predicate) = named(triple.predicate.as_str()) else {
                continue;
            };
            if let (NamedOrBlankNode::NamedNode(subject), Term::NamedNode(object)) =
                (&triple.subject, &triple.object)
            {
                let pair = (subject.to_string(), object.to_string());
                if seen.insert((predicate, pair.clone())) {
                    tree.entry(predicate).or_default().push(pair);
                }
            }
        }
    }
    tree
});

fn named(predicate: &str) -> Option<&'static str> {
    PREDICATES.into_iter().find(|name| *name == predicate)
}

/// The statements of the core with `predicate` that the active graph of `ctx` does not state
/// itself. None when the active graph is not the default graph of a dataset that has them.
pub(super) fn statements(ctx: &Ctx, predicate: &str) -> Result<Vec<&'static Pair>, String> {
    let wanted = named(predicate).filter(|_| ctx.core_tree);
    let Some(pairs) = wanted.and_then(|predicate| TREE.get(predicate)) else {
        return Ok(Vec::new());
    };
    let mut open: Vec<&'static Pair> = pairs.iter().collect();
    let mut subjects: Vec<String> = pairs.iter().map(|(subject, _)| subject.clone()).collect();
    subjects.dedup();
    source::in_all_parts(ctx, Some(&subjects), |part| {
        open.retain(|pair| !stated(part, predicate, pair));
        Ok(())
    })?;
    Ok(open)
}

/// Whether the statement is one of the core that the active graph does not state itself.
pub(super) fn is_core(ctx: &Ctx, predicate: &str, subject: &str, object: &str) -> bool {
    let core = statements(ctx, predicate).unwrap_or_default();
    core.iter()
        .any(|(from, to)| from == subject && to == object)
}

fn stated(part: &GraphView, predicate: &str, pair: &Pair) -> bool {
    part.edge_properties.get(pair).is_some_and(|blobs| {
        blobs
            .iter()
            .filter_map(|blob| medulla_types::msgpack::decode_edge_relationship(blob))
            .any(|relation| relation == predicate)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sparql::{execute, execute_explained, Dataset, Projection};
    use medulla_graph_core::graph::GraphCore;
    use medulla_query_types::rdf_report::ProofSource;

    const PREFIXES: &str = "PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#> \
        PREFIX owl: <http://www.w3.org/2002/07/owl#> \
        PREFIX core: <https://knuckles-team.github.io/ontology/core#> \
        PREFIX t: <https://example.org/t#> ";

    fn view(turtle: &str) -> GraphView {
        let core = GraphCore::new();
        let triples = crate::mapping::parse_turtle(turtle).unwrap();
        let mut iris = crate::mapping::IriStore::default();
        crate::mapping::load_triples(&core, &mut iris, "t", triples).unwrap();
        core.analysis_snapshot()
    }

    fn rows(dataset: &Dataset, query: &str) -> usize {
        let query = format!("{PREFIXES}{query}");
        let outcome = execute(dataset, &query, &Projection::raw(), None).unwrap();
        outcome.into_table().solutions.len()
    }

    /// A class of the graph under a core class that lies below another core class.
    fn below(tree: &HashMap<&'static str, Vec<Pair>>) -> (String, String) {
        let edges = &tree[PREDICATES[0]];
        edges
            .iter()
            .find(|(_, parent)| edges.iter().any(|(child, _)| child == parent))
            .map(|(child, parent)| (child.clone(), parent.clone()))
            .expect("the core has classes below classes")
    }

    // spec: MEDULLA-FEDERATED-QUERY-R767
    #[test]
    fn every_vocabulary_of_the_core_parses() {
        let sources = medulla_graph_schema_sources::GraphSchemaSources::default();
        for (id, document) in sources.ontologies() {
            assert!(crate::mapping::parse_turtle(document).is_ok(), "{id}");
        }
        for predicate in PREDICATES {
            assert!(TREE.contains_key(predicate), "{predicate}");
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R767
    #[test]
    fn a_path_goes_through_the_core_and_nothing_else_of_it_shows() {
        let (child, parent) = below(&TREE);
        let own = view(&format!(
            "<https://example.org/t#Own> a <http://www.w3.org/2002/07/owl#Class> ; \
             <{}> {child} .",
            PREDICATES[0]
        ));
        let dataset = Dataset::new(&own, Vec::new());
        let path = |target: &str| format!("SELECT ?x {{ t:Own rdfs:subClassOf+ {target} }}");
        assert_eq!(rows(&dataset, &path(&child)), 1);
        assert_eq!(rows(&dataset, &path(&parent)), 1);
        // No class, no label and no statement of the core stands in the graph itself.
        assert_eq!(rows(&dataset, "SELECT ?c { ?c a owl:Class }"), 1);
        assert_eq!(rows(&dataset, "SELECT ?s { ?s rdfs:label ?l }"), 0);
        assert_eq!(rows(&dataset, "SELECT * { ?s ?p ?o }"), 2);
        // The class itself is the start of its own path of any length.
        let reflexive = format!("SELECT ?x {{ ?x rdfs:subClassOf* {parent} }}");
        assert!(rows(&dataset, &reflexive) >= 3);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R767
    #[test]
    fn mixed_and_inverse_paths_go_through_the_core_and_a_bound_variable_does_not() {
        let (child, parent) = below(&TREE);
        let own = view(&format!(
            "<https://example.org/t#Own> <{}> {child} . \
             <https://example.org/t#one> <https://example.org/t#about> <https://example.org/t#Own> .",
            PREDICATES[0]
        ));
        let dataset = Dataset::new(&own, Vec::new());
        for (query, found) in [
            (
                format!("SELECT * {{ t:one t:about/rdfs:subClassOf* {parent} }}"),
                1,
            ),
            (
                format!("SELECT * {{ {parent} ^rdfs:subClassOf+ t:Own }}"),
                1,
            ),
            (
                format!("SELECT * {{ {parent} (^rdfs:subClassOf)+/^t:about t:one }}"),
                1,
            ),
            (
                format!("SELECT * {{ {child} (rdfs:subClassOf|t:about) {parent} }}"),
                1,
            ),
            // Only a predicate that stands in the pattern itself names one of the four.
            (
                format!("SELECT * {{ VALUES ?p {{ rdfs:subClassOf }} {child} ?p {parent} }}"),
                0,
            ),
        ] {
            assert_eq!(rows(&dataset, &query), found, "{query}");
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R767
    #[test]
    fn a_named_graph_and_a_from_clause_read_exactly_their_graphs() {
        let own =
            view("<https://example.org/t#a> <https://example.org/t#p> <https://example.org/t#b> .");
        let named = vec![("https://example.org/g".to_string(), &own)];
        let dataset = Dataset::new(&own, named.clone());
        let query = "SELECT * { GRAPH <https://example.org/g> { ?a rdfs:subClassOf ?b } }";
        assert_eq!(rows(&dataset, query), 0);
        let from = "SELECT * FROM <https://example.org/g> { ?a rdfs:subClassOf ?b }";
        assert_eq!(rows(&dataset, from), 0);
        assert_eq!(
            rows(
                &Dataset::resolved(&own, named),
                "SELECT * { ?a rdfs:subClassOf ?b }"
            ),
            0
        );
        assert!(rows(&dataset, "SELECT * { ?a rdfs:subClassOf ?b }") > 1_000);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R767
    #[test]
    fn a_statement_both_state_counts_once_and_a_proof_names_the_core() {
        let (child, parent) = below(&TREE);
        let empty = GraphView::default();
        let query = format!("{PREFIXES}SELECT ?c {{ ?c rdfs:subClassOf {parent} }}");
        let alone = rows(&Dataset::new(&empty, Vec::new()), &query[PREFIXES.len()..]);
        let own = view(&format!("{child} <{}> {parent} .", PREDICATES[0]));
        let dataset = Dataset::new(&own, Vec::new());
        assert_eq!(rows(&dataset, &query[PREFIXES.len()..]), alone);

        let core = Dataset::new(&empty, Vec::new());
        let (_, proofs) = execute_explained(&core, &query, &Projection::raw()).unwrap();
        assert!(!proofs.is_empty());
        for witness in proofs.iter().flat_map(|proof| &proof.witnesses) {
            assert_eq!(witness.source, Some(ProofSource::CoreVocabulary {}));
        }
        let (table, proofs) = execute_explained(&dataset, &query, &Projection::raw()).unwrap();
        let at = table
            .solutions
            .iter()
            .position(|row| row["c"].to_ntriples() == child)
            .unwrap();
        assert_eq!(
            proofs[at].witnesses[0].source, None,
            "the graph states it too"
        );
    }
}
