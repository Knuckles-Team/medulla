//! Metadata contract of the bundled ontology modules (MEDULLA-TYPED-PACKS-R815 to R818, R820).
//!
//! A module is a registered core ontology document: an entry of the core catalog that carries
//! an ontology document. Every module declares one `owl:Ontology` header, and the header
//! carries the metadata an importer reads.

use std::collections::BTreeMap;
use std::path::PathBuf;

use medulla_graph_core::graph::{optional_core_modules, GraphSchemaSources, SchemaSourceOrigin};
use medulla_rdf::mapping::parse_turtle;
use medulla_rdf::oxrdf::{NamedOrBlankNode, Term, Triple};

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const OWL_ONTOLOGY: &str = "http://www.w3.org/2002/07/owl#Ontology";
const OWL_VERSION_IRI: &str = "http://www.w3.org/2002/07/owl#versionIRI";
const OWL_VERSION_INFO: &str = "http://www.w3.org/2002/07/owl#versionInfo";

/// One registered module: its catalog module name, registered version and ontology text.
struct Module {
    name: String,
    version: u32,
    text: String,
}

/// Every registered module: the default catalog's ontology documents and the optional modules.
fn modules() -> Vec<Module> {
    let sources = GraphSchemaSources::default();
    let mut out: Vec<Module> = optional_core_modules()
        .into_iter()
        .map(|m| Module {
            name: m.module.to_string(),
            version: m.version,
            text: m.ontology.to_string(),
        })
        .collect();
    for source in sources.core.values() {
        let SchemaSourceOrigin::Core {
            module, version, ..
        } = &source.origin
        else {
            continue;
        };
        if let Some(text) = &source.ontology_ttl {
            out.push(Module {
                name: module.clone(),
                version: *version,
                text: text.to_string(),
            });
        }
    }
    out
}

fn triples(module: &Module) -> Vec<Triple> {
    parse_turtle(&module.text)
        .unwrap_or_else(|e| panic!("module {} does not parse: {e}", module.name))
}

/// The `owl:Ontology` header subjects of a module.
fn headers(module: &Module, triples: &[Triple]) -> Vec<String> {
    let found: Vec<String> = triples
        .iter()
        .filter(|t| {
            t.predicate.as_str() == RDF_TYPE
                && matches!(&t.object, Term::NamedNode(n) if n.as_str() == OWL_ONTOLOGY)
        })
        .filter_map(|t| match &t.subject {
            NamedOrBlankNode::NamedNode(n) => Some(n.as_str().to_string()),
            NamedOrBlankNode::BlankNode(_) => None,
        })
        .collect();
    assert_eq!(
        found.len(),
        1,
        "module {} must declare exactly one owl:Ontology header, found {found:?}",
        module.name
    );
    found
}

fn objects<'a>(triples: &'a [Triple], subject: &str, predicate: &str) -> Vec<&'a Term> {
    triples
        .iter()
        .filter(|t| {
            t.predicate.as_str() == predicate
                && matches!(&t.subject, NamedOrBlankNode::NamedNode(n) if n.as_str() == subject)
        })
        .map(|t| &t.object)
        .collect()
}

// spec: MEDULLA-TYPED-PACKS-R815
#[test]
fn every_module_declares_a_version_iri_and_version_info() {
    let modules = modules();
    assert!(
        modules.len() >= 58,
        "the registry holds at least 58 ontology modules (57 attached, 1 optional), found {}",
        modules.len()
    );
    // The catalog keys by module name, so a second `core_specs` entry for one module would
    // silently replace the first. The registry source is read to report that defect.
    let registry = include_str!("../../medulla-graph-core/src/graph/schema_sources.rs");
    let mut declared: BTreeMap<&str, usize> = BTreeMap::new();
    for line in registry.lines() {
        if let Some(rest) = line.trim().strip_prefix("module: \"") {
            if let Some(name) = rest.split('"').next() {
                *declared.entry(name).or_default() += 1;
            }
        }
    }
    let duplicates: Vec<&str> = declared
        .iter()
        .filter(|(_, n)| **n > 1)
        .map(|(m, _)| *m)
        .collect();
    assert!(
        duplicates.is_empty(),
        "core_specs registers a module twice: {duplicates:?}"
    );

    let mut failures = Vec::new();
    for module in &modules {
        let t = triples(module);
        let iri = &headers(module, &t)[0];
        let version_iris = objects(&t, iri, OWL_VERSION_IRI);
        let version_infos = objects(&t, iri, OWL_VERSION_INFO);
        let expected_suffix = format!("/v{}", module.version);
        match version_iris.as_slice() {
            [Term::NamedNode(v)] if v.as_str() == format!("{iri}{expected_suffix}") => {}
            [Term::NamedNode(v)] => failures.push(format!(
                "{}: owl:versionIRI {} must be {iri}{expected_suffix}",
                module.name,
                v.as_str()
            )),
            other => failures.push(format!(
                "{}: owl:versionIRI must be declared once, found {}",
                module.name,
                other.len()
            )),
        }
        match version_infos.as_slice() {
            [Term::Literal(l)] if l.value() == module.version.to_string() => {}
            other => failures.push(format!(
                "{}: owl:versionInfo must be \"{}\", found {other:?}",
                module.name, module.version
            )),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
const RDFS_COMMENT: &str = "http://www.w3.org/2000/01/rdf-schema#comment";
const SKOS_DEFINITION: &str = "http://www.w3.org/2004/02/skos/core#definition";
const DCTERMS: &str = "http://purl.org/dc/terms/";
const SAME_AS: &str = "http://www.w3.org/2002/07/owl#sameAs";
const ALIAS_OF: &str = "https://knuckles-team.github.io/ontology/core#aliasOf";

/// One ontology file of the module directory (shapes companions excluded) with its text.
fn ontology_files() -> Vec<(String, String)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ontology");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("the ontology directory reads") {
        let path = entry.expect("directory entry").path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if name.ends_with(".ttl") && !name.ends_with(".shapes.ttl") {
            let text = std::fs::read_to_string(&path).expect("module file reads");
            out.push((name, text));
        }
    }
    out.sort();
    out
}

/// The 1-based line of the first occurrence of a literal's quoted text, for a failure message.
fn line_of(text: &str, value: &str) -> usize {
    let quoted = format!("\"{}\"", value.replace('\n', "\\n"));
    text.lines()
        .position(|l| l.contains(&quoted))
        .map_or(0, |i| i + 1)
}

// spec: MEDULLA-TYPED-PACKS-R816
#[test]
fn no_label_literal_is_untagged() {
    let mut failures = Vec::new();
    let mut tagged = 0usize;
    // The ontology files on disk, and every registered document (the generated decision module
    // has no file in the tree).
    let mut documents = ontology_files();
    documents.extend(
        modules()
            .into_iter()
            .map(|m| (format!("module {}", m.name), m.text)),
    );
    for (name, text) in documents {
        let parsed = parse_turtle(&text).unwrap_or_else(|e| panic!("{name} does not parse: {e}"));
        for t in &parsed {
            let p = t.predicate.as_str();
            if p != RDFS_LABEL && p != RDFS_COMMENT && p != SKOS_DEFINITION {
                continue;
            }
            if let Term::Literal(l) = &t.object {
                if l.language().is_none() {
                    failures.push(format!(
                        "{name}:{} untagged {} literal \"{}\"",
                        line_of(&text, l.value()),
                        p.rsplit(['#', '/']).next().unwrap_or(p),
                        l.value()
                    ));
                } else {
                    tagged += 1;
                }
            }
        }
    }
    assert!(
        tagged > 5000,
        "the bundled modules carry thousands of tagged literals, found {tagged}"
    );
    assert!(
        failures.is_empty(),
        "{} plain-string literal(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// spec: MEDULLA-TYPED-PACKS-R817
#[test]
fn every_module_declares_a_license() {
    // The license is the one the repository declares, read from its LICENSE file.
    let license =
        std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../LICENSE"))
            .expect("the repository LICENSE reads");
    assert!(
        license.starts_with("MIT License"),
        "the repository declares the MIT license, found {:?}",
        license.lines().next()
    );
    let expected = "https://opensource.org/licenses/MIT";
    let predicate = format!("{DCTERMS}license");
    let mut failures = Vec::new();
    for module in modules() {
        let t = triples(&module);
        let iri = &headers(&module, &t)[0];
        match objects(&t, iri, &predicate).as_slice() {
            [Term::NamedNode(n)] if n.as_str() == expected => {}
            other => failures.push(format!(
                "{}: dcterms:license must be <{expected}>, found {other:?}",
                module.name
            )),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The `owl:sameAs` facts a saturation derives from one `:aliasOf` link under `documents`.
fn same_as_facts(documents: &[String]) -> Vec<(String, String, String)> {
    let mut all = Vec::new();
    for text in documents {
        all.extend(parse_turtle(text).expect("module parses"));
    }
    all.extend(
        parse_turtle(&format!(
            "<urn:test:secondary> <{ALIAS_OF}> <urn:test:authoritative> .\n"
        ))
        .expect("link parses"),
    );
    medulla_reasoner::owl::saturate_object_properties(&all)
        .into_iter()
        .filter(|f| f.predicate == format!("<{SAME_AS}>"))
        .map(|f| (f.subject, f.predicate, f.object))
        .collect()
}

// spec: MEDULLA-TYPED-PACKS-R820
#[test]
fn the_default_core_entails_no_same_as_and_the_optional_module_does() {
    let default_documents: Vec<String> = GraphSchemaSources::default()
        .core
        .values()
        .filter_map(|source| source.ontology_ttl.as_ref().map(|t| t.to_string()))
        .collect();
    assert!(
        same_as_facts(&default_documents).is_empty(),
        "the default core never entails owl:sameAs from :aliasOf"
    );
    // No attached core document declares an owl:sameAs axiom (prose mentions stay).
    for text in &default_documents {
        for t in parse_turtle(text).expect("module parses") {
            assert!(
                t.predicate.as_str() != "http://www.w3.org/2000/01/rdf-schema#subPropertyOf"
                    || !matches!(&t.object, Term::NamedNode(n) if n.as_str() == SAME_AS),
                "a default core module declares a sub-property of owl:sameAs: {t}"
            );
        }
    }
    let optional = optional_core_modules();
    assert_eq!(optional.len(), 1, "one optional module is registered");
    assert_eq!(optional[0].module, "identity-links");
    let mut with_module = default_documents.clone();
    with_module.push(optional[0].ontology.to_string());
    let facts = same_as_facts(&with_module);
    assert!(
        facts.contains(&(
            "<urn:test:secondary>".to_string(),
            format!("<{SAME_AS}>"),
            "<urn:test:authoritative>".to_string()
        )),
        "importing the identity module makes an alias link merge identity: {facts:?}"
    );
}
