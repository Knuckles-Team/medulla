//! The ontology slice one extraction unit needs (MEDULLA-INGEST-WORKER-R913.1, R913.2).
//!
//! The SDK worker sends one text unit and the engine answers the classes and properties most
//! relevant to it, so the worker's prompt stays small. Selection is the engine's choice: each
//! class (label and comment) is scored against the unit by candidate-local BM25, and, when the
//! request carries the unit's embedding, by cosine against the class text embedded with the one
//! text embedder the Uql path binds; the two ranks fuse by reciprocal rank. A tenant ontology of
//! `max_classes` classes or fewer is returned whole (`bypassed`). Nothing here writes or reads a
//! clock.

use std::collections::{BTreeMap, BTreeSet};

use medulla_decision_stats_records::decision::bm25;
use medulla_graph_schema_sources::GraphSchemaSources;
use medulla_ingestion_types::extracted_fact::TripleWire;
use medulla_ingestion_types::ingest_rules::subclass_closure;
use medulla_ingestion_types::ingestion_wire::{
    OntologySlice, OntologySliceRequest, SliceClass, SliceProperty,
};
use medulla_method_contract::contract::{EngineErrorCode, ServerErrorCode};
use medulla_rdf::oxrdf::{Literal, NamedNode, NamedOrBlankNode, Term, Triple};
use sha2::{Digest as _, Sha256};

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
const RDFS_COMMENT: &str = "http://www.w3.org/2000/01/rdf-schema#comment";
const RDFS_DOMAIN: &str = "http://www.w3.org/2000/01/rdf-schema#domain";
const RDFS_RANGE: &str = "http://www.w3.org/2000/01/rdf-schema#range";
const RDFS_SUBCLASS_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
const SKOS_ALT_LABEL: &str = "http://www.w3.org/2004/02/skos/core#altLabel";
const SH: &str = "http://www.w3.org/ns/shacl#";
const RDF_FIRST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first";
const RDF_REST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest";
const RDF_NIL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nil";
const XSD_NS: &str = "http://www.w3.org/2001/XMLSchema#";
const OWL_FUNCTIONAL: &str = "http://www.w3.org/2002/07/owl#FunctionalProperty";
/// The most alternative labels a slice class carries.
const MAX_LABELS: usize = 8;
/// The longest comment a slice term carries.
const MAX_COMMENT_BYTES: usize = 1_024;
/// The most `sh:in` values a slice property carries.
const MAX_ALLOWED_VALUES: usize = 64;
const CLASS_TYPES: [&str; 2] = [
    "http://www.w3.org/2002/07/owl#Class",
    "http://www.w3.org/2000/01/rdf-schema#Class",
];
/// The reciprocal-rank constant of the two scoring arms.
const RRF_K: f64 = 60.0;

/// A slice refusal: the wire code and its detail. Nothing was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SliceRefusal {
    /// The wire code of the refusal.
    pub code: String,
    /// The detail of the refusal.
    pub detail: String,
}

impl SliceRefusal {
    fn invalid(detail: impl Into<String>) -> Self {
        Self {
            code: EngineErrorCode::InvalidArgument.as_str().to_string(),
            detail: detail.into(),
        }
    }

    /// The wire error text `CODE: detail`.
    pub fn message(&self) -> String {
        format!("{}: {}", self.code, self.detail)
    }
}

/// The text embedder the unit's class texts are embedded with: `text` to a vector, or the
/// embedder's failure.
pub type SliceEmbedder<'a> = &'a dyn Fn(&str) -> Result<Vec<f32>, String>;

#[derive(Default)]
struct ClassEntry {
    label: String,
    description: String,
    labels: Vec<String>,
}

#[derive(Default)]
struct PropertyEntry {
    label: String,
    comment: Option<String>,
    domains: BTreeSet<String>,
    ranges: BTreeSet<String>,
    functional: bool,
}

/// What the tenant shapes constrain one property to (MEDULLA-INGEST-WORKER-R913.5).
#[derive(Clone, Default)]
struct Constraint {
    min_count: Option<u32>,
    max_count: Option<u32>,
    datatype: Option<String>,
    allowed: Option<BTreeSet<String>>,
}

impl Constraint {
    /// Fold another shape's constraint in: two shapes that disagree give the stricter bound.
    fn tighten(&mut self, other: &Constraint) {
        self.min_count = match (self.min_count, other.min_count) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        self.max_count = match (self.max_count, other.max_count) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        if self.datatype.is_none() {
            self.datatype.clone_from(&other.datatype);
        }
        self.allowed = match (self.allowed.take(), &other.allowed) {
            (Some(a), Some(b)) => Some(a.intersection(b).cloned().collect()),
            (a, b) => a.or_else(|| b.clone()),
        };
    }
}

/// The classes, properties and direct subclass edges of the tenant ontology.
#[derive(Default)]
struct TenantOntology {
    classes: BTreeMap<String, ClassEntry>,
    properties: BTreeMap<String, PropertyEntry>,
    direct: BTreeMap<String, BTreeSet<String>>,
}

fn local_name(iri: &str) -> &str {
    iri.rsplit(['#', '/']).next().unwrap_or(iri)
}

/// The triples of the admitted ontology: the ontology documents of the graph's dynamic schema
/// sources. The engine's own core vocabulary is not the tenant's ontology and is not read.
fn tenant_triples(sources: &GraphSchemaSources) -> Result<Vec<Triple>, SliceRefusal> {
    let mut triples = Vec::new();
    for source in sources.dynamic.values() {
        let Some(document) = source.ontology_ttl.as_deref() else {
            continue;
        };
        triples.extend(
            medulla_rdf::mapping::parse_turtle(document).map_err(|error| SliceRefusal {
                code: ServerErrorCode::Internal.as_str().to_string(),
                detail: error,
            })?,
        );
    }
    Ok(triples)
}

/// The triples of the tenant shapes documents.
fn shape_triples(sources: &GraphSchemaSources) -> Result<Vec<Triple>, SliceRefusal> {
    let mut triples = Vec::new();
    for (_, document) in sources.shapes() {
        triples.extend(
            medulla_rdf::mapping::parse_turtle(document).map_err(|error| SliceRefusal {
                code: ServerErrorCode::Internal.as_str().to_string(),
                detail: error,
            })?,
        );
    }
    Ok(triples)
}

fn clip(text: &str) -> String {
    let mut end = text.len().min(MAX_COMMENT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// Read the admitted ontology from its triples.
fn read_ontology(triples: Vec<Triple>) -> TenantOntology {
    let mut labels: BTreeMap<String, String> = BTreeMap::new();
    let mut alt_labels: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut comments: BTreeMap<String, String> = BTreeMap::new();
    let mut class_iris: BTreeSet<String> = BTreeSet::new();
    let mut functional: BTreeSet<String> = BTreeSet::new();
    let mut ontology = TenantOntology::default();
    for triple in triples {
        let NamedOrBlankNode::NamedNode(subject) = &triple.subject else {
            continue;
        };
        let subject = subject.as_str().to_string();
        match (triple.predicate.as_str(), &triple.object) {
            (RDF_TYPE, Term::NamedNode(class)) if CLASS_TYPES.contains(&class.as_str()) => {
                class_iris.insert(subject);
            }
            (RDF_TYPE, Term::NamedNode(class)) if class.as_str() == OWL_FUNCTIONAL => {
                functional.insert(subject);
            }
            (RDFS_LABEL, Term::Literal(label)) => {
                labels
                    .entry(subject)
                    .or_insert_with(|| label.value().to_string());
            }
            (SKOS_ALT_LABEL, Term::Literal(label)) => {
                alt_labels
                    .entry(subject)
                    .or_default()
                    .insert(label.value().to_string());
            }
            (RDFS_COMMENT, Term::Literal(comment)) => {
                comments.insert(subject, comment.value().to_string());
            }
            (RDFS_DOMAIN, Term::NamedNode(class)) => {
                ontology
                    .properties
                    .entry(subject)
                    .or_default()
                    .domains
                    .insert(class.as_str().to_string());
            }
            (RDFS_RANGE, Term::NamedNode(class)) => {
                ontology
                    .properties
                    .entry(subject)
                    .or_default()
                    .ranges
                    .insert(class.as_str().to_string());
            }
            (RDFS_SUBCLASS_OF, Term::NamedNode(parent)) => {
                class_iris.insert(subject.clone());
                class_iris.insert(parent.as_str().to_string());
                ontology
                    .direct
                    .entry(subject)
                    .or_default()
                    .insert(parent.as_str().to_string());
            }
            _ => {}
        }
    }
    for iri in class_iris {
        let label = labels
            .get(&iri)
            .cloned()
            .unwrap_or_else(|| local_name(&iri).to_string());
        let description = comments.get(&iri).cloned().unwrap_or_default();
        // `rdfs:label` first, then the alternative labels, at most eight in all.
        let mut all_labels: Vec<String> = labels.get(&iri).cloned().into_iter().collect();
        for alt in alt_labels.get(&iri).into_iter().flatten() {
            if !all_labels.contains(alt) {
                all_labels.push(alt.clone());
            }
        }
        all_labels.truncate(MAX_LABELS);
        ontology.classes.insert(
            iri,
            ClassEntry {
                label,
                description,
                labels: all_labels,
            },
        );
    }
    for (iri, property) in &mut ontology.properties {
        property.label = labels
            .get(iri)
            .cloned()
            .unwrap_or_else(|| local_name(iri).to_string());
        property.comment = comments.get(iri).map(|comment| clip(comment));
        property.functional = functional.contains(iri);
    }
    ontology
}

/// The object of `subject predicate ?` when it is an IRI.
fn iri_object<'a>(
    triples: &'a [Triple],
    subject: &NamedOrBlankNode,
    predicate: &str,
) -> Vec<&'a str> {
    triples
        .iter()
        .filter(|t| &t.subject == subject && t.predicate.as_str() == predicate)
        .filter_map(|t| match &t.object {
            Term::NamedNode(node) => Some(node.as_str()),
            _ => None,
        })
        .collect()
}

fn count_of(triples: &[Triple], subject: &NamedOrBlankNode, predicate: &str) -> Option<u32> {
    triples
        .iter()
        .find(|t| &t.subject == subject && t.predicate.as_str() == predicate)
        .and_then(|t| match &t.object {
            Term::Literal(literal) => literal.value().parse().ok(),
            _ => None,
        })
}

/// The members of the RDF list headed at `head`, as text.
fn list_members(triples: &[Triple], head: &Term) -> Vec<String> {
    let mut members = Vec::new();
    let mut node = head.clone();
    for _ in 0..=MAX_ALLOWED_VALUES * 4 {
        let subject = match &node {
            Term::NamedNode(n) if n.as_str() == RDF_NIL => break,
            Term::NamedNode(n) => NamedOrBlankNode::NamedNode(n.clone()),
            Term::BlankNode(b) => NamedOrBlankNode::BlankNode(b.clone()),
            _ => break,
        };
        let first = triples
            .iter()
            .find(|t| t.subject == subject && t.predicate.as_str() == RDF_FIRST);
        let rest = triples
            .iter()
            .find(|t| t.subject == subject && t.predicate.as_str() == RDF_REST);
        match (first, rest) {
            (Some(first), Some(rest)) => {
                members.push(match &first.object {
                    Term::NamedNode(n) => n.as_str().to_string(),
                    Term::Literal(l) => l.value().to_string(),
                    other => other.to_string(),
                });
                node = rest.object.clone();
            }
            _ => break,
        }
    }
    members
}

/// The constraints the shapes put on `(target class, path)`, from property shapes whose node
/// shape names the class by `sh:targetClass`.
fn read_constraints(triples: &[Triple]) -> BTreeMap<(String, String), Constraint> {
    let target = format!("{SH}targetClass");
    let property = format!("{SH}property");
    let mut out: BTreeMap<(String, String), Constraint> = BTreeMap::new();
    for shape in triples.iter().filter(|t| t.predicate.as_str() == target) {
        let Term::NamedNode(class) = &shape.object else {
            continue;
        };
        for link in triples
            .iter()
            .filter(|t| t.subject == shape.subject && t.predicate.as_str() == property)
        {
            let holder = match &link.object {
                Term::NamedNode(n) => NamedOrBlankNode::NamedNode(n.clone()),
                Term::BlankNode(b) => NamedOrBlankNode::BlankNode(b.clone()),
                _ => continue,
            };
            let Some(path) = iri_object(triples, &holder, &format!("{SH}path"))
                .first()
                .map(|p| (*p).to_string())
            else {
                continue;
            };
            let allowed = triples
                .iter()
                .find(|t| t.subject == holder && t.predicate.as_str() == format!("{SH}in"))
                .map(|t| list_members(triples, &t.object).into_iter().collect());
            let constraint = Constraint {
                min_count: count_of(triples, &holder, &format!("{SH}minCount")),
                max_count: count_of(triples, &holder, &format!("{SH}maxCount")),
                datatype: iri_object(triples, &holder, &format!("{SH}datatype"))
                    .first()
                    .map(|d| (*d).to_string()),
                allowed,
            };
            out.entry((class.as_str().to_string(), path))
                .or_default()
                .tighten(&constraint);
        }
    }
    out
}

fn slice_class(iri: &str, entry: &ClassEntry) -> SliceClass {
    SliceClass {
        iri: iri.to_string(),
        label: entry.label.clone(),
        description: entry.description.clone(),
        labels: entry.labels.clone(),
        comment: (!entry.description.is_empty()).then(|| clip(&entry.description)),
    }
}

/// The 1-based ranks of the `(key, score)` pairs, best first, ties by key. Only a positive score
/// has a rank.
fn ranks(mut scored: Vec<(String, f64)>) -> BTreeMap<String, u32> {
    scored.retain(|(_, score)| *score > 0.0);
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored
        .into_iter()
        .enumerate()
        .map(|(index, (key, _))| (key, u32::try_from(index + 1).unwrap_or(u32::MAX)))
        .collect()
}

fn cosine(a: &[f32], b: &[f32]) -> f64 {
    let (mut dot, mut norm_a, mut norm_b) = (0.0f64, 0.0f64, 0.0f64);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (f64::from(*x), f64::from(*y));
        dot += x * y;
        norm_a += x * x;
        norm_b += y * y;
    }
    if norm_a == 0.0 || norm_b == 0.0 {
        0.0
    } else {
        dot / (norm_a.sqrt() * norm_b.sqrt())
    }
}

/// The slice of the tenant ontology `request.unit_text` needs.
///
/// Refusals, all before any write: `INVALID_ARGUMENT` for an empty or oversized `unit_text`, a
/// `max_classes` outside 1 to 256, a malformed `unit_embedding`, a `unit_embedding` with no bound
/// `embed`, and an embedding of another width than the embedder's; `ONTOLOGY_NOT_ADMITTED` when
/// the graph holds no admitted ontology class; `ONTOLOGY_HIERARCHY_CYCLE` for a cyclic hierarchy.
/// The slice carries each class's labels and comment, each property's comment, datatype and
/// the cardinality and value constraints of the tenant shapes, and one `slice_digest`
/// (MEDULLA-INGEST-WORKER-R913.5).
pub fn slice_for_unit(
    sources: &GraphSchemaSources,
    request: &OntologySliceRequest,
    embed: Option<SliceEmbedder<'_>>,
) -> Result<OntologySlice, SliceRefusal> {
    request.validate().map_err(SliceRefusal::invalid)?;
    let ontology = read_ontology(tenant_triples(sources)?);
    let constraints = read_constraints(&shape_triples(sources)?);
    slice_over(ontology, &constraints, request, embed)
}

/// The slice of one held proposal (`request.proposal_id`): its triples stand for the tenant
/// ontology and its functional properties stand for `sh:maxCount 1` (MEDULLA-INGEST-WORKER-R913.5).
pub fn slice_for_proposal(
    proposal: &medulla_ingestion_types::ontology_proposal::OntologyProposal,
    request: &OntologySliceRequest,
    embed: Option<SliceEmbedder<'_>>,
) -> Result<OntologySlice, SliceRefusal> {
    request.validate().map_err(SliceRefusal::invalid)?;
    let triples = proposal_triples(proposal).map_err(|error| SliceRefusal {
        code: ServerErrorCode::Internal.as_str().to_string(),
        detail: error,
    })?;
    slice_over(read_ontology(triples), &BTreeMap::new(), request, embed)
}

/// The proposal's triples as RDF terms.
pub fn proposal_triples(
    proposal: &medulla_ingestion_types::ontology_proposal::OntologyProposal,
) -> Result<Vec<Triple>, String> {
    proposal.to_triples().iter().map(triple_from_wire).collect()
}

/// One wire triple as an RDF triple; a literal keeps its datatype, a plain string is a simple
/// literal.
pub fn triple_from_wire(wire: &TripleWire) -> Result<Triple, String> {
    let node = |iri: &str| NamedNode::new(iri).map_err(|error| format!("bad IRI {iri}: {error}"));
    let object: Term = match &wire.datatype {
        None => node(&wire.object)?.into(),
        Some(datatype) if datatype == &format!("{XSD_NS}string") => {
            Literal::new_simple_literal(&wire.object).into()
        }
        Some(datatype) => Literal::new_typed_literal(&wire.object, node(datatype)?).into(),
    };
    Ok(Triple::new(
        node(&wire.subject)?,
        node(&wire.predicate)?,
        object,
    ))
}

fn slice_over(
    ontology: TenantOntology,
    constraints: &BTreeMap<(String, String), Constraint>,
    request: &OntologySliceRequest,
    embed: Option<SliceEmbedder<'_>>,
) -> Result<OntologySlice, SliceRefusal> {
    if ontology.classes.is_empty() {
        return Err(SliceRefusal {
            code: ServerErrorCode::OntologyNotAdmitted.as_str().to_string(),
            detail: "the graph holds no admitted ontology class".to_string(),
        });
    }
    let closure = subclass_closure(&ontology.direct).map_err(|refusal| SliceRefusal {
        code: refusal.code(),
        detail: refusal.to_string(),
    })?;
    let max = usize::try_from(request.max_classes).unwrap_or(usize::MAX);
    let bypassed = ontology.classes.len() <= max;
    let chosen: Vec<&String> = if bypassed {
        ontology.classes.keys().collect()
    } else {
        select_classes(&ontology, request, embed, max)?
    };
    let classes: Vec<SliceClass> = chosen
        .iter()
        .map(|iri| slice_class(iri, &ontology.classes[*iri]))
        .collect();
    // A property is connected when its domain or range is a returned class or one of its
    // superclasses.
    let mut reached: BTreeSet<&str> = BTreeSet::new();
    for iri in &chosen {
        reached.insert(iri.as_str());
        if let Some(supers) = closure.get(*iri) {
            reached.extend(supers.iter().map(String::as_str));
        }
    }
    let properties = ontology
        .properties
        .iter()
        .filter(|(_, property)| {
            bypassed
                || property
                    .domains
                    .iter()
                    .chain(&property.ranges)
                    .any(|class| reached.contains(class.as_str()))
        })
        .map(|(iri, property)| {
            // Constraints come from the shapes that target a sliced class or a superclass of
            // one; two shapes that disagree give the stricter bound.
            let mut constraint = Constraint::default();
            for ((class, path), found) in constraints {
                if path == iri && reached.contains(class.as_str()) {
                    constraint.tighten(found);
                }
            }
            if property.functional {
                constraint.tighten(&Constraint {
                    max_count: Some(1),
                    ..Constraint::default()
                });
            }
            let range_datatype = property
                .ranges
                .iter()
                .find(|range| range.starts_with(XSD_NS))
                .cloned();
            SliceProperty {
                iri: iri.clone(),
                label: property.label.clone(),
                domains: property.domains.iter().cloned().collect(),
                ranges: property.ranges.iter().cloned().collect(),
                comment: property.comment.clone(),
                datatype: range_datatype.or(constraint.datatype),
                min_count: constraint.min_count,
                max_count: constraint.max_count,
                allowed_values: constraint
                    .allowed
                    .map(|values| values.into_iter().take(MAX_ALLOWED_VALUES).collect())
                    .unwrap_or_default(),
            }
        })
        .collect();
    let mut slice = OntologySlice {
        classes,
        properties,
        bypassed,
        slice_digest: String::new(),
    };
    slice.slice_digest = slice_digest(&slice)?;
    Ok(slice)
}

/// SHA-256 hex of the canonical JSON of the slice without its digest.
pub fn slice_digest(slice: &OntologySlice) -> Result<String, SliceRefusal> {
    let mut value = serde_json::to_value(slice).map_err(|error| SliceRefusal {
        code: ServerErrorCode::Internal.as_str().to_string(),
        detail: error.to_string(),
    })?;
    if let Some(object) = value.as_object_mut() {
        object.remove("slice_digest");
    }
    let bytes = serde_json::to_vec(&value).map_err(|error| SliceRefusal {
        code: ServerErrorCode::Internal.as_str().to_string(),
        detail: error.to_string(),
    })?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

/// The `max` best classes by fused rank, best first.
fn select_classes<'a>(
    ontology: &'a TenantOntology,
    request: &OntologySliceRequest,
    embed: Option<SliceEmbedder<'_>>,
    max: usize,
) -> Result<Vec<&'a String>, SliceRefusal> {
    let iris: Vec<&String> = ontology.classes.keys().collect();
    let documents: Vec<String> = iris
        .iter()
        .map(|iri| {
            let entry = &ontology.classes[*iri];
            format!("{} {}", entry.label, entry.description)
        })
        .collect();
    let documents: Vec<&str> = documents.iter().map(String::as_str).collect();
    let lexical = ranks(
        iris.iter()
            .zip(bm25::scores(&documents, &request.unit_text))
            .map(|(iri, score)| ((*iri).clone(), score))
            .collect(),
    );
    let semantic = match request.unit_embedding.as_deref() {
        None => None,
        Some(unit) => {
            let embed = embed.ok_or_else(|| {
                SliceRefusal::invalid("unit_embedding needs a bound text embedder")
            })?;
            let mut scored = Vec::with_capacity(iris.len());
            for (iri, document) in iris.iter().zip(&documents) {
                let vector = embed(document).map_err(|error| SliceRefusal {
                    code: ServerErrorCode::Internal.as_str().to_string(),
                    detail: error,
                })?;
                if vector.len() != unit.len() {
                    return Err(SliceRefusal::invalid(format!(
                        "unit_embedding holds {} values; the text embedder answers {}",
                        unit.len(),
                        vector.len()
                    )));
                }
                scored.push(((*iri).clone(), cosine(unit, &vector)));
            }
            Some(ranks(scored))
        }
    };
    let mut fused: Vec<(&String, f64)> = iris
        .iter()
        .map(|iri| {
            let score: f64 = [
                lexical.get(*iri),
                semantic.as_ref().and_then(|r| r.get(*iri)),
            ]
            .into_iter()
            .flatten()
            .map(|rank| 1.0 / (RRF_K + f64::from(*rank)))
            .sum();
            (*iri, score)
        })
        .filter(|(_, score)| *score > 0.0)
        .collect();
    fused.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    fused.truncate(max);
    Ok(fused.into_iter().map(|(iri, _)| iri).collect())
}
