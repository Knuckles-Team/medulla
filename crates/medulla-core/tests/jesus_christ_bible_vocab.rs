//! The jesus-christ-ethiopian-bible domain vocabulary: ten classes over the 88-book
//! Ethiopian Orthodox canon and the historical-evidence archive for Jesus of Nazareth,
//! each extending a core foundation class (:Document, :Event, :Place, :Concept).
//!
//! The generic contracts (metadata header, untagged literals, license, core extension)
//! are checked by `ontology_module_metadata.rs` and `ontology_modules_extend_core.rs`;
//! this test pins the module's own shape: the ten classes, their parents, and that the
//! default catalog carries the module.

use medulla_graph_schema_sources::GraphSchemaSources;
use medulla_graph_schema_sources::SchemaSourceOrigin;
use medulla_rdf::mapping::parse_turtle;
use medulla_rdf::oxrdf::{NamedNode, NamedOrBlankNode, Term, Triple};

const MODULE_IRI: &str = "https://knuckles-team.github.io/ontology/jesus_christ_ethiopian_bible";
const KG: &str = "https://knuckles-team.github.io/ontology/core#";
const OWL: &str = "http://www.w3.org/2002/07/owl#";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";

/// The ten mined knowledge-graph domains of the skill-graph, with the core parent each
/// class extends.
const CLASSES: [(&str, &str); 10] = [
    ("EthiopianCanonBook", "Document"),
    ("CanonTextProvenance", "Concept"),
    ("ChronologicalEvent", "Event"),
    ("ProphecyConnection", "Concept"),
    ("GenealogicalLineage", "Concept"),
    ("BiblicalPlace", "Place"),
    ("ChristologicalTitle", "Concept"),
    ("InterfaithReference", "Concept"),
    ("AncientWitnessTestimony", "Document"),
    ("ScriptureTranslation", "Document"),
];

fn has_iri(triples: &[Triple], subject: &str, predicate: &str, object: &str) -> bool {
    triples.contains(&Triple::new(
        NamedNode::new(subject).unwrap(),
        NamedNode::new(predicate).unwrap(),
        NamedNode::new(object).unwrap(),
    ))
}

#[test]
fn ten_classes_declared_with_their_parents() {
    let triples = parse_turtle(include_str!(
        "../ontology/jesus_christ_ethiopian_bible-v1.ttl"
    ))
    .expect("the jesus-christ-ethiopian-bible vocabulary parses");
    for (class, parent) in CLASSES {
        assert!(
            has_iri(
                &triples,
                &format!("{KG}{class}"),
                &format!("{RDF}type"),
                &format!("{OWL}Class")
            ),
            "class {class} is declared as an owl:Class"
        );
        assert!(
            has_iri(
                &triples,
                &format!("{KG}{class}"),
                &format!("{RDFS}subClassOf"),
                &format!("{KG}{parent}")
            ),
            "class {class} extends the core :{parent}"
        );
    }
}

#[test]
fn the_module_declares_its_header_once() {
    let triples = parse_turtle(include_str!(
        "../ontology/jesus_christ_ethiopian_bible-v1.ttl"
    ))
    .expect("the jesus-christ-ethiopian-bible vocabulary parses");
    let headers: Vec<_> = triples
        .iter()
        .filter(|t| {
            t.predicate.as_str() == format!("{RDF}type")
                && matches!(&t.object, Term::NamedNode(n) if n.as_str() == format!("{OWL}Ontology"))
        })
        .filter_map(|t| match &t.subject {
            NamedOrBlankNode::NamedNode(n) => Some(n.as_str().to_string()),
            NamedOrBlankNode::BlankNode(_) => None,
        })
        .collect();
    assert_eq!(headers, vec![MODULE_IRI.to_string()]);
    assert!(has_iri(
        &triples,
        MODULE_IRI,
        &format!("{OWL}versionIRI"),
        &format!("{MODULE_IRI}/v1")
    ));
    assert!(
        triples.iter().any(|t| {
            t.predicate.as_str() == format!("{OWL}versionInfo")
                && matches!(&t.object, Term::Literal(l) if l.value() == "1")
        }),
        "the header declares owl:versionInfo \"1\""
    );
}

#[test]
fn the_default_catalog_carries_the_module() {
    let sources = GraphSchemaSources::default();
    let source = sources
        .core
        .get("core:jesus_christ_ethiopian_bible@1")
        .unwrap_or_else(|| {
            panic!("the default catalog carries core:jesus_christ_ethiopian_bible@1")
        });
    match &source.origin {
        SchemaSourceOrigin::Core {
            module, version, ..
        } => {
            assert_eq!(module, "jesus_christ_ethiopian_bible");
            assert_eq!(*version, 1);
        }
        other => panic!("unexpected origin {other:?}"),
    }
    let ontology = source
        .ontology_ttl
        .as_deref()
        .expect("the module carries an ontology document");
    assert!(ontology.contains("EthiopianCanonBook"));
    assert!(ontology.contains("ScriptureTranslation"));
}
