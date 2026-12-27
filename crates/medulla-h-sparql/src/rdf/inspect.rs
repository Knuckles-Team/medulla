//! `OntologyInspect`: the engine reads ontology and shapes documents for
//! callers that own no RDF parser — the named classes and properties with their
//! labels, domains and ranges, the SHACL target classes, and the canonical digest a
//! connector manifest pins. Inline documents or the request graph's composed
//! GraphSchema sources; read-only either way.

use std::collections::{BTreeMap, BTreeSet};

use medulla_rdf::oxrdf::{NamedOrBlankNode, Term, Triple};
use medulla_types_contract::contract::{Digest256, ServerErrorCode};
use {
    medulla_catalog_source_types::ontology_inspection::OntologyClassView,
    medulla_catalog_source_types::ontology_inspection::OntologyCoverageView,
    medulla_catalog_source_types::ontology_inspection::OntologyCrosswalkView,
    medulla_catalog_source_types::ontology_inspection::OntologyExternalCoverageView,
    medulla_catalog_source_types::ontology_inspection::OntologyInspection,
    medulla_catalog_source_types::ontology_inspection::OntologyPropertyView,
    medulla_catalog_source_types::ontology_inspection::OntologyUnmappedClassView,
    medulla_catalog_source_types::ontology_inspection::MAX_INSPECT_DOCUMENTS,
};

use medulla_graph_core::graph::GraphCore;
use medulla_graph_schema_sources::GraphSchemaSources;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
const RDFS_COMMENT: &str = "http://www.w3.org/2000/01/rdf-schema#comment";
const RDFS_SUBCLASS_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
const RDFS_DOMAIN: &str = "http://www.w3.org/2000/01/rdf-schema#domain";
const RDFS_RANGE: &str = "http://www.w3.org/2000/01/rdf-schema#range";
const OWL_CLASS: &str = "http://www.w3.org/2002/07/owl#Class";
const OWL_ONTOLOGY: &str = "http://www.w3.org/2002/07/owl#Ontology";
const OWL_OBJECT_PROPERTY: &str = "http://www.w3.org/2002/07/owl#ObjectProperty";
const OWL_DATATYPE_PROPERTY: &str = "http://www.w3.org/2002/07/owl#DatatypeProperty";
const OWL_SYMMETRIC_PROPERTY: &str = "http://www.w3.org/2002/07/owl#SymmetricProperty";
const SH_TARGET_CLASS: &str = "http://www.w3.org/ns/shacl#targetClass";
/// The per-subject predicates a vocabulary view is built from.
const TRACKED: &[&str] = &[
    RDF_TYPE,
    RDFS_LABEL,
    RDFS_COMMENT,
    RDFS_SUBCLASS_OF,
    RDFS_DOMAIN,
    RDFS_RANGE,
];

pub(super) fn handle_ontology_inspect(
    req_id: u64,
    core: &GraphCore,
    graph: &str,
    documents: &[String],
    source_ids: &[String],
) -> Response {
    match inspect(core, graph, documents, source_ids) {
        Ok(view) => Response::ok(
            req_id,
            ResultPayload::of::<
                medulla_protocol_types_result_contract::result_contract::reasoning::OntologyInspect,
            >(view),
        ),
        Err(error) => Response::err(req_id, format!("OntologyInspect: {error}")),
    }
}

/// The documents one inspection reads and the identity it reports for them.
struct Inspected {
    triples: Vec<Triple>,
    schema_digests: Vec<String>,
    composed_digest: Option<String>,
    crosswalks: Vec<OntologyCrosswalkView>,
    coverage: Vec<OntologyCoverageView>,
    external_coverage: Vec<OntologyExternalCoverageView>,
}

fn inspect(
    core: &GraphCore,
    graph: &str,
    documents: &[String],
    source_ids: &[String],
) -> Result<OntologyInspection, String> {
    let inspected = if documents.is_empty() {
        composed_documents(&core.schema_sources(), graph, source_ids)?
    } else if source_ids.is_empty() {
        inline_documents(documents)?
    } else {
        return Err("give documents or source_ids, not both".to_string());
    };
    Ok(inspection_of(inspected))
}

/// The composed GraphSchema's ontology properties, reduced to what NL grounding
/// links onto stored keys (MEDULLA-FEDERATED-QUERY-R058.4.8). The same composed
/// documents and vocabulary view `OntologyInspect` serves; an unreadable
/// composition links nothing.
#[cfg(feature = "nl-query")]
pub fn composed_ontology_properties(
    sources: &GraphSchemaSources,
) -> Vec<medulla_nlq::nl::context::OntologyProperty> {
    let Ok(inspected) = composed_documents(sources, "", &[]) else {
        return Vec::new();
    };
    let view = inspection_of(inspected);
    view.object_properties
        .into_iter()
        .chain(view.datatype_properties)
        .map(|property| medulla_nlq::nl::context::OntologyProperty {
            name: iri_local_name(&property.iri).to_string(),
            label: property.label,
            domains: property
                .domains
                .iter()
                .map(|domain| iri_local_name(domain).to_string())
                .collect(),
        })
        .collect()
}

/// The composed GraphSchema's class and property IRIs and their namespaces, the
/// vocabulary NL grounding checks embedded SPARQL and ontology IRIs against
/// (MEDULLA-FEDERATED-QUERY-R058.4.7.2.5). The same composed documents
/// `OntologyInspect` serves. `None` when the graph has no readable composed
/// schema, so a schema-less graph is not checked against nothing.
#[cfg(feature = "nl-query")]
pub fn composed_vocabulary(
    sources: &GraphSchemaSources,
) -> Option<medulla_nlq::nl::ground_sources::RdfVocabulary> {
    let inspected = composed_documents(sources, "", &[]).ok()?;
    let view = inspection_of(inspected);
    let terms = view
        .classes
        .into_iter()
        .map(|class| class.iri)
        .chain(view.object_properties.into_iter().map(|p| p.iri))
        .chain(view.datatype_properties.into_iter().map(|p| p.iri));
    let vocabulary = medulla_nlq::nl::ground_sources::RdfVocabulary::from_terms(terms);
    (!vocabulary.terms.is_empty()).then_some(vocabulary)
}

#[cfg(feature = "nl-query")]
fn iri_local_name(iri: &str) -> &str {
    iri.rsplit(['#', '/']).next().unwrap_or(iri)
}

fn inline_documents(documents: &[String]) -> Result<Inspected, String> {
    if documents.len() > MAX_INSPECT_DOCUMENTS {
        return Err(format!(
            "{} documents exceed the maximum of {MAX_INSPECT_DOCUMENTS}",
            documents.len()
        ));
    }
    let named: Vec<(String, &str)> = documents
        .iter()
        .enumerate()
        .map(|(index, document)| (format!("documents[{index}]"), document.as_str()))
        .collect();
    parsed(&named, None)
}

fn composed_documents(
    sources: &GraphSchemaSources,
    graph: &str,
    source_ids: &[String],
) -> Result<Inspected, String> {
    let wanted: BTreeSet<&str> = source_ids.iter().map(String::as_str).collect();
    let selected: Vec<(String, &str)> = sources
        .all()
        .filter(|(id, _)| wanted.is_empty() || wanted.contains(id))
        .flat_map(|(id, source)| {
            [source.shapes_ttl.as_deref(), source.ontology_ttl.as_deref()]
                .into_iter()
                .flatten()
                .map(move |document| (id.to_string(), document))
        })
        .collect();
    // A source exists when it is attached, even if it carries no document (an
    // empty pack has neither ontology nor shapes).
    let found: BTreeSet<&str> = sources.all().map(|(id, _)| id).collect();
    if let Some(missing) = wanted.iter().find(|id| !found.contains(**id)) {
        return Err(format!("unknown GraphSchema source '{missing}'"));
    }
    let mut inspected = parsed(&selected, Some(sources.composed_digest().to_hex()))?;
    inspected.crosswalks = crosswalk_views(sources, &wanted);
    inspected.coverage = coverage_views(sources, graph, &wanted);
    inspected.external_coverage = external_coverage_views(sources, &wanted);
    Ok(inspected)
}

/// The committed crosswalks of the selected sources, sorted by source class,
/// target class and source id (MEDULLA-TYPED-PACKS-R071.1.3, R071.1.5).
fn crosswalk_views(
    sources: &GraphSchemaSources,
    wanted: &BTreeSet<&str>,
) -> Vec<OntologyCrosswalkView> {
    let mut views: Vec<OntologyCrosswalkView> = sources
        .all()
        .filter(|(id, _)| wanted.is_empty() || wanted.contains(id))
        .flat_map(|(id, source)| {
            source
                .crosswalks
                .iter()
                .map(move |record| OntologyCrosswalkView {
                    source_id: id.to_string(),
                    source_class_iri: record.source_class_iri.clone(),
                    target_class_iri: record.target_class_iri.clone(),
                    relation: relation_name(record.relation).to_string(),
                    source_revision: record.source_revision.clone(),
                    target_vocabulary_revision: record.target_vocabulary_revision.clone(),
                    origin: record.origin.clone(),
                    crosswalk_digest: record.content_digest.clone(),
                })
        })
        .collect();
    views.sort_by(|left, right| {
        (
            &left.source_class_iri,
            &left.target_class_iri,
            &left.source_id,
        )
            .cmp(&(
                &right.source_class_iri,
                &right.target_class_iri,
                &right.source_id,
            ))
    });
    views
}

/// The coverage each selected pack source stored at activation, sorted by source
/// id (MEDULLA-TYPED-PACKS-R097.2.3). Read as stored: the activation computed it
/// once with `compute_coverage_of`, and the inspection never recomputes it. The
/// revision comes from the source's own crosswalk records, which activation
/// proved equal to the pinned revision.
fn coverage_views(
    sources: &GraphSchemaSources,
    graph: &str,
    wanted: &BTreeSet<&str>,
) -> Vec<OntologyCoverageView> {
    let mut views: Vec<OntologyCoverageView> = sources
        .all()
        .filter(|(id, _)| wanted.is_empty() || wanted.contains(id))
        .filter_map(|(id, source)| {
            let bound = source.crosswalk_coverage.as_ref()?;
            // A coverage bound to another graph is not this graph's.
            if bound.binding.graph != graph {
                return None;
            }
            let coverage = &bound.coverage;
            let revision = source.crosswalks.first()?.source_revision.clone();
            Some(OntologyCoverageView {
                source_id: id.to_string(),
                source_revision: revision,
                declared: coverage.declared,
                mapped: coverage.mapped.clone(),
                unmapped: coverage
                    .unmapped
                    .iter()
                    .map(|entry| OntologyUnmappedClassView {
                        class_iri: entry.class_iri.clone(),
                        reason: "no_declared_mapping".to_string(),
                    })
                    .collect(),
                source_digest: coverage.source_digest.clone(),
                tenant_id: bound.binding.tenant_id.clone(),
                graph: bound.binding.graph.clone(),
                pack_record_id: bound.binding.pack_record_id.clone(),
                target_vocabulary_revisions: bound.binding.target_vocabulary_revisions.clone(),
                schema_digest: bound.binding.schema_digest.clone(),
            })
        })
        .collect();
    views.sort_by(|left, right| left.source_id.cmp(&right.source_id));
    views
}

/// The external-schema coverage each selected pack source stored at activation,
/// sorted by source id, then source schema digest (MEDULLA-TYPED-PACKS-R097.2.7.3).
/// Read as stored: the activation computed it with `compute_external_coverage`.
fn external_coverage_views(
    sources: &GraphSchemaSources,
    wanted: &BTreeSet<&str>,
) -> Vec<OntologyExternalCoverageView> {
    let mut views: Vec<OntologyExternalCoverageView> = sources
        .all()
        .filter(|(id, _)| wanted.is_empty() || wanted.contains(id))
        .flat_map(|(id, source)| {
            source
                .external_coverage
                .iter()
                .map(move |coverage| OntologyExternalCoverageView {
                    source_id: id.to_string(),
                    coverage: coverage.clone(),
                })
        })
        .collect();
    views.sort_by(|left, right| {
        (&left.source_id, left.coverage.source_schema_digest.to_hex()).cmp(&(
            &right.source_id,
            right.coverage.source_schema_digest.to_hex(),
        ))
    });
    views
}

/// The relation's wire name, as `VocabularyCrosswalkRelation` serializes it.
fn relation_name(
    relation: medulla_catalog_types::domain_pack::VocabularyCrosswalkRelation,
) -> &'static str {
    use medulla_catalog_types::domain_pack::VocabularyCrosswalkRelation as R;
    match relation {
        R::SeeAlso => "see_also",
        R::SkosExactMatch => "skos_exact_match",
        R::SkosCloseMatch => "skos_close_match",
        R::SkosBroadMatch => "skos_broad_match",
        R::SkosNarrowMatch => "skos_narrow_match",
    }
}

fn parsed(
    documents: &[(String, &str)],
    composed_digest: Option<String>,
) -> Result<Inspected, String> {
    let mut triples = Vec::new();
    let mut digests = BTreeSet::new();
    for (name, document) in documents {
        if document.len() > medulla_catalog_types::graph_schema::MAX_SCHEMA_DOCUMENT_BYTES {
            return Err(format!(
                "{}: {name}: exceeds the maximum of {} bytes",
                ServerErrorCode::TurtleInvalid.as_str(),
                medulla_catalog_types::graph_schema::MAX_SCHEMA_DOCUMENT_BYTES
            ));
        }
        let document_triples = medulla_rdf::mapping::parse_turtle_bounded(
            document,
            medulla_graph_schema_sources::MAX_SCHEMA_DOCUMENT_TRIPLES,
        )
        .map_err(|error| medulla_rdf::mapping::turtle_refusal(name, document, &error))?;
        triples.extend(document_triples);
        digests.insert(Digest256::sha256(document.as_bytes()).to_hex());
    }
    Ok(Inspected {
        triples,
        schema_digests: digests.into_iter().collect(),
        composed_digest,
        crosswalks: Vec::new(),
        coverage: Vec::new(),
        external_coverage: Vec::new(),
    })
}

fn inspection_of(inspected: Inspected) -> OntologyInspection {
    let committed = inspected.composed_digest.is_some();
    let facts = Facts::collect(&inspected.triples);
    let lines: BTreeSet<String> = inspected
        .triples
        .iter()
        .map(|triple| format!("{triple} ."))
        .collect();
    OntologyInspection {
        schema_digests: inspected.schema_digests,
        composed_digest: inspected.composed_digest,
        triple_count: lines.len() as u64,
        canonical_digest: canonical_digest(&inspected.triples, &lines),
        ontologies: facts
            .typed(OWL_ONTOLOGY)
            .map(|(iri, _)| iri.clone())
            .collect(),
        classes: facts.classes(),
        object_properties: facts.properties(OWL_OBJECT_PROPERTY),
        datatype_properties: facts.properties(OWL_DATATYPE_PROPERTY),
        shape_target_classes: facts.targets.into_iter().collect(),
        committed,
        crosswalks: inspected.crosswalks,
        coverage: inspected.coverage,
        external_coverage: inspected.external_coverage,
    }
}

/// sha256 over the sorted distinct N-Triples lines joined by newlines — the same
/// bytes a blank-node-free graph's `urdna2015-sha256` identity hashes. Blank-node
/// labels are parser-assigned, so a document with any has no canonical digest here.
fn canonical_digest(triples: &[Triple], lines: &BTreeSet<String>) -> Option<String> {
    if triples.iter().any(has_blank_node) {
        return None;
    }
    let joined = lines
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n");
    Some(Digest256::sha256(joined.as_bytes()).to_hex())
}

fn has_blank_node(triple: &Triple) -> bool {
    matches!(triple.subject, NamedOrBlankNode::BlankNode(_))
        || matches!(triple.object, Term::BlankNode(_))
}

/// The tracked values of each named subject, and every named SHACL target.
#[derive(Default)]
struct Facts {
    subjects: BTreeMap<String, BTreeMap<&'static str, BTreeSet<String>>>,
    targets: BTreeSet<String>,
}

impl Facts {
    fn collect(triples: &[Triple]) -> Self {
        let mut facts = Self::default();
        for triple in triples {
            facts.record(triple);
        }
        facts
    }

    fn record(&mut self, triple: &Triple) {
        let predicate = triple.predicate.as_str();
        if predicate == SH_TARGET_CLASS {
            if let Term::NamedNode(target) = &triple.object {
                self.targets.insert(target.as_str().to_string());
            }
            return;
        }
        let Some(value) = term_value(predicate, &triple.object) else {
            return;
        };
        let (NamedOrBlankNode::NamedNode(subject), Some(key)) = (
            &triple.subject,
            TRACKED.iter().find(|tracked| **tracked == predicate),
        ) else {
            return;
        };
        self.subjects
            .entry(subject.as_str().to_string())
            .or_default()
            .entry(*key)
            .or_default()
            .insert(value);
    }

    fn typed(
        &self,
        class: &str,
    ) -> impl Iterator<Item = (&String, &BTreeMap<&'static str, BTreeSet<String>>)> {
        let class = class.to_string();
        self.subjects.iter().filter(move |(_, values)| {
            values
                .get(RDF_TYPE)
                .is_some_and(|types| types.contains(&class))
        })
    }

    fn classes(&self) -> Vec<OntologyClassView> {
        self.typed(OWL_CLASS)
            .map(|(iri, values)| OntologyClassView {
                iri: iri.clone(),
                label: first(values, RDFS_LABEL),
                comment: first(values, RDFS_COMMENT),
                parents: all(values, RDFS_SUBCLASS_OF),
            })
            .collect()
    }

    fn properties(&self, kind: &str) -> Vec<OntologyPropertyView> {
        self.typed(kind)
            .map(|(iri, values)| OntologyPropertyView {
                iri: iri.clone(),
                label: first(values, RDFS_LABEL),
                comment: first(values, RDFS_COMMENT),
                domains: all(values, RDFS_DOMAIN),
                ranges: all(values, RDFS_RANGE),
                symmetric: values
                    .get(RDF_TYPE)
                    .is_some_and(|types| types.contains(OWL_SYMMETRIC_PROPERTY)),
            })
            .collect()
    }
}

/// Vocabulary links must remain named terms; only annotations use lexical text.
fn term_value(predicate: &str, term: &Term) -> Option<String> {
    match term {
        Term::NamedNode(node) => Some(node.as_str().to_string()),
        Term::Literal(literal) if matches!(predicate, RDFS_LABEL | RDFS_COMMENT) => {
            Some(literal.value().to_string())
        }
        _ => None,
    }
}

fn first(values: &BTreeMap<&'static str, BTreeSet<String>>, key: &str) -> Option<String> {
    values.get(key).and_then(|set| set.iter().next().cloned())
}

fn all(values: &BTreeMap<&'static str, BTreeSet<String>>, key: &str) -> Vec<String> {
    values
        .get(key)
        .map(|set| set.iter().cloned().collect())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "inspect_tests.rs"]
mod tests;
