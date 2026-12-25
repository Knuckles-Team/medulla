//! Deterministic composition and validation of keyed graph schema sources.

#[cfg(feature = "shacl")]
mod accepted;
#[cfg(feature = "shacl")]
pub(crate) mod compiled;
#[cfg(feature = "shacl")]
mod kept_core;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::{Arc, OnceLock};

use medulla_rdf::oxrdf::{BlankNode, Graph, NamedOrBlankNode, Term, Triple};

use medulla_graph_schema_sources::GraphSchemaSource;
use medulla_graph_schema_sources::GraphSchemaSources;
use medulla_graph_schema_sources::SchemaSourceOrigin;

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const SH_NODE_SHAPE: &str = "http://www.w3.org/ns/shacl#NodeShape";
const SH_PROPERTY_SHAPE: &str = "http://www.w3.org/ns/shacl#PropertyShape";
const OWL_ONTOLOGY: &str = "http://www.w3.org/2002/07/owl#Ontology";
const OWL_IMPORTS: &str = "http://www.w3.org/2002/07/owl#imports";
const SH_SPARQL: &str = "http://www.w3.org/ns/shacl#sparql";
const SH_SELECT: &str = "http://www.w3.org/ns/shacl#select";
const SH_ASK: &str = "http://www.w3.org/ns/shacl#ask";
const SHAPE_OWNING_PREDICATES: &[&str] = &[
    "http://www.w3.org/ns/shacl#targetClass",
    "http://www.w3.org/ns/shacl#targetNode",
    "http://www.w3.org/ns/shacl#targetSubjectsOf",
    "http://www.w3.org/ns/shacl#targetObjectsOf",
    "http://www.w3.org/ns/shacl#property",
    "http://www.w3.org/ns/shacl#path",
];
const OWL_DECLARATION_OBJECTS: &[&str] = &[
    "http://www.w3.org/2002/07/owl#Class",
    "http://www.w3.org/2002/07/owl#ObjectProperty",
    "http://www.w3.org/2002/07/owl#DatatypeProperty",
    "http://www.w3.org/2002/07/owl#AnnotationProperty",
    "http://www.w3.org/2002/07/owl#Ontology",
];

/// A validated schema composition: the merged shapes graph and ontology triples.
#[derive(Debug)]
pub struct ComposedSchema {
    /// The composed SHACL shapes, parsed once for every write they check
    /// (MEDULLA-DURABLE-KERNEL-R064).
    policy: Arc<medulla_shacl::CompiledPolicy>,
    /// The composed ontology triples; those on the kept core are joined when they are first read.
    ontology: OnceLock<Vec<Triple>>,
    /// Whether the full-ABox tableau already accepted the ontology.
    pub(crate) abox_consistent: parking_lot::Mutex<bool>,
    /// The kept core and what the attached sources add to it, when it was composed so.
    entering: Option<kept_core::Entering>,
}

impl ComposedSchema {
    /// The composed SHACL shapes graph.
    pub fn shapes(&self) -> &Graph {
        self.policy.graph()
    }

    /// The composed ontology triples, in order. The first call copies the core's: a caller that
    /// walks them once takes [`Self::triples`].
    pub fn ontology(&self) -> &[Triple] {
        let entering = self.entering.iter();
        self.ontology
            .get_or_init(|| entering.flat_map(|e| e.triples()).cloned().collect())
    }

    /// The composed ontology triples, in order, without a copy.
    pub fn triples(&self) -> impl Iterator<Item = &Triple> {
        let joined = self.ontology.get();
        let entering = self.entering.iter().filter(move |_| joined.is_none());
        let joined = joined.into_iter().flatten();
        joined.chain(entering.flat_map(|e| e.triples()))
    }

    /// The composed SHACL shapes as the write guard holds them.
    pub fn policy(&self) -> &Arc<medulla_shacl::CompiledPolicy> {
        &self.policy
    }

    /// Whether the full-ABox tableau has already accepted this composition, so
    /// the next entering-schema check of the same sources is a memo hit.
    pub fn abox_verified(&self) -> bool {
        *self.abox_consistent.lock()
    }
}

/// How many installed source sets keep their composition at hand.
const INSTALLED_CAPACITY: usize = 16;

/// The composition of the sources a graph has installed (MEDULLA-DURABLE-KERNEL-R064.2). An
/// installed set never changes, so its document digests are proven the first time it is seen:
/// the same set, or an equal one read back from the store, is neither hashed nor composed again.
pub fn compose_installed(sources: &Arc<GraphSchemaSources>) -> Result<Arc<ComposedSchema>, String> {
    type Installed = Vec<(Arc<GraphSchemaSources>, Arc<ComposedSchema>)>;
    static INSTALLED: parking_lot::Mutex<Installed> = parking_lot::Mutex::new(Vec::new());
    let same = |held: &Arc<GraphSchemaSources>| {
        Arc::ptr_eq(held, sources) || (held.dynamic == sources.dynamic && held.core == sources.core)
    };
    {
        let mut installed = INSTALLED.lock();
        if let Some(index) = installed.iter().position(|(held, _)| same(held)) {
            let entry = installed.remove(index);
            let composed = Arc::clone(&entry.1);
            installed.push(entry);
            return Ok(composed);
        }
    }
    let composed = validate_and_compose(sources)?;
    let mut installed = INSTALLED.lock();
    if installed.len() >= INSTALLED_CAPACITY {
        installed.remove(0);
    }
    installed.push((Arc::clone(sources), Arc::clone(&composed)));
    Ok(composed)
}

/// The validated composition of `sources`, compiled at most once per content
/// identity (`composition_digest`, see [`compiled`]) and shared by every graph
/// that composes the same schema.
pub fn validate_and_compose(sources: &GraphSchemaSources) -> Result<Arc<ComposedSchema>, String> {
    sources.validate()?;
    compose_checked(sources)
}

/// [`validate_and_compose`] of sources whose document digests are proven.
fn compose_checked(sources: &GraphSchemaSources) -> Result<Arc<ComposedSchema>, String> {
    if sources.dynamic.is_empty() {
        static IMMUTABLE_CORE: OnceLock<Result<Arc<ComposedSchema>, String>> = OnceLock::new();
        return IMMUTABLE_CORE
            .get_or_init(|| compose_validated_sources(sources).map(Arc::new))
            .clone();
    }
    compiled::compiled_schemas().get_or_compile(sources.composition_digest(), || {
        compose_validated_sources(sources)
    })
}

/// Search steps (deterministic rule rounds and explored branches, see
/// `medulla_reasoner::tableau::is_consistent_within`) the full-ABox tableau may spend where schema
/// ENTERS a graph. Measured 2026-09-22 on the build host: the shipped core corpus
/// (1 384 individuals, 3 521 role assertions) is decided within 10⁶ steps and not
/// within 10⁵; this allows ten times the corpus for the attached documents.
const SCHEMA_ENTRY_ABOX_STEPS: u64 = 10_000_000;

/// [`SCHEMA_ENTRY_ABOX_STEPS`] as a budget; beyond it the attach fails closed.
const SCHEMA_ENTRY_ABOX_BUDGET: medulla_reasoner::owl::DerivationBudget =
    medulla_reasoner::owl::DerivationBudget::new(SCHEMA_ENTRY_ABOX_STEPS);

/// [`validate_and_compose`] plus the full-ABox tableau consistency check (EH-355
/// operator ruling, option (c)): run where schema ENTERS a graph — `GraphSchema`
/// attach and ConnectorPack projection — but not on restore, which replays schema that
/// already passed here and checks the terminology only. Bounded by
/// [`SCHEMA_ENTRY_ABOX_BUDGET`]: an ABox the tableau cannot decide within it is refused
/// with `VALIDATION_BUDGET_EXCEEDED`, never admitted undecided. An accepted
/// verdict is remembered, on the shared compiled entry and by its digest, which outlasts it.
pub fn validate_entering_schema(sources: &GraphSchemaSources) -> Result<(), String> {
    sources.validate()?;
    accepted::AcceptedSchemas::process().check(sources, SCHEMA_ENTRY_ABOX_STEPS, || {
        let composed = compose_checked(sources)?;
        composed.policy().require_applied_targets()?;
        composed.require_abox_consistency(SCHEMA_ENTRY_ABOX_BUDGET)
    })
}

/// Compose `sources` onto the core this process keeps ([`kept_core`]). Whatever that does not
/// accept is composed as a whole, which decides and names the reason.
pub(super) fn compose_validated_sources(
    sources: &GraphSchemaSources,
) -> Result<ComposedSchema, String> {
    match kept_core::compose(sources) {
        Some(composed) => Ok(composed),
        None => compose_whole(sources),
    }
}

/// Compose every source from its document.
fn compose_whole(sources: &GraphSchemaSources) -> Result<ComposedSchema, String> {
    let shapes = compose_documents(sources.shapes(), true)?;
    let ontology = compose_documents(sources.ontologies(), false)?;
    validate_named_shape_ownership(shapes.iter())?;
    validate_core_declaration_ownership(sources)?;
    let ontology: Vec<Triple> = ontology.into_iter().map(|part| part.triple).collect();
    medulla_reasoner::owl::validate_supported_profile(&ontology)?;

    let mut shape_graph = Graph::new();
    for part in &shapes {
        shape_graph.insert(&part.triple);
    }
    // TERMINOLOGY scope (EH-355, operator ruling (c)): this composition runs on every
    // restore and read, and decides whether the composed SCHEMA is coherent — the
    // unsatisfiable classes it reports below. The EL/RL completion still sees every
    // triple, but it classifies classes, not individuals; the individual assertions are
    // decided by the full-ABox tableau where schema enters a graph
    // ([`validate_entering_schema`]), not again on each restore.
    let classification = medulla_reasoner::tableau::reason_dl_terminology(&ontology);
    if !classification.consistent {
        let nothing = "<http://www.w3.org/2002/07/owl#Nothing>";
        let unsatisfiable: Vec<&str> = classification
            .subsumers
            .iter()
            .filter(|(_, supers)| supers.contains(nothing))
            .map(|(class, _)| class.as_str())
            .collect();
        return Err(format!(
            "ONTOLOGY_INCONSISTENT: unsatisfiable classes: {:?}",
            unsatisfiable
        ));
    }
    let policy = medulla_shacl::CompiledPolicy::compile(shape_graph);
    note_wide_shapes(sources, &wide_shapes(&policy));
    Ok(ComposedSchema {
        policy: Arc::new(policy),
        ontology: OnceLock::from(ontology),
        abox_consistent: parking_lot::Mutex::new(false),
        entering: None,
    })
}

/// The shapes of a policy whose reach has no bound, with the reason, and those it checks at
/// every write.
#[derive(Debug, Default)]
struct WideShapes {
    count: usize,
    offenders: String,
    always_checked: Vec<String>,
}

fn wide_shapes(policy: &medulla_shacl::CompiledPolicy) -> WideShapes {
    let report = medulla_shacl::radius::focus_radius_report(policy.graph());
    WideShapes {
        count: report.unbounded_by.len(),
        offenders: report
            .unbounded_by
            .iter()
            .map(|(shape, reason)| format!("{shape} ({reason})"))
            .collect::<Vec<_>>()
            .join("; "),
        always_checked: policy.always_checked(),
    }
}

/// Name, once per composition, every shape whose reach has no bound: a write that touches what
/// such a shape reads is checked over the whole graph (MEDULLA-TYPED-PACKS-R051.2). The shapes
/// checked at every write are named beside them.
fn note_wide_shapes(sources: &GraphSchemaSources, wide: &WideShapes) {
    if wide.count == 0 && wide.always_checked.is_empty() {
        return;
    }
    let digest = sources.composed_digest().to_hex();
    tracing::info!(
        digest = &digest[..12],
        unbounded_shapes = wide.count,
        offenders = wide.offenders.as_str(),
        always_checked = ?wide.always_checked,
        "shapes that read beyond a write's neighbourhood"
    );
}

/// One triple of a composition, with the rendering it is ordered by and the source it is of.
#[derive(Debug)]
struct Composed {
    source: String,
    key: String,
    triple: Triple,
}

/// What a composition already holds: its document digests and its triples' renderings.
#[derive(Debug, Default)]
struct Held {
    documents: BTreeSet<String>,
    triples: HashSet<String>,
}

fn compose_documents<'a>(
    documents: impl Iterator<Item = (&'a str, &'a str)>,
    shapes: bool,
) -> Result<Vec<Composed>, String> {
    compose_beside(&Held::default(), documents, shapes)
}

/// The triples `documents` add to what is already `held`, in order.
fn compose_beside<'a>(
    held: &Held,
    documents: impl Iterator<Item = (&'a str, &'a str)>,
    shapes: bool,
) -> Result<Vec<Composed>, String> {
    let mut composed: Vec<Composed> = Vec::new();
    let mut seen = HashSet::new();
    let mut seen_documents = BTreeSet::new();
    for (source_id, document) in documents {
        reject_base_directive(source_id, document, shapes)?;
        // The parse that judged the claims of the document at its attach.
        let (document_digest, parsed) = medulla_graph_schema_sources::parsed_document(document)
            .map_err(|error| {
                format!(
                    "{}: source '{source_id}': {error}",
                    if shapes {
                        "SHAPES_INVALID"
                    } else {
                        "ONTOLOGY_INVALID"
                    }
                )
            })?;
        let document_digest = document_digest.to_hex();
        if held.documents.contains(&document_digest) || !seen_documents.insert(document_digest) {
            continue;
        }
        let parsed = parsed.triples();
        if parsed.len() > medulla_graph_schema_sources::MAX_SCHEMA_DOCUMENT_TRIPLES {
            return Err(format!(
                "SCHEMA_SOURCES_TOO_LARGE: source '{source_id}' has {} triples; maximum is {}",
                parsed.len(),
                medulla_graph_schema_sources::MAX_SCHEMA_DOCUMENT_TRIPLES
            ));
        }
        validate_imports(source_id, parsed, shapes)?;
        if shapes {
            reject_remote_sparql_service(source_id, parsed)?;
        }
        let scope = hex::encode(
            medulla_types_contract::contract::Digest256::sha256(source_id.as_bytes()).as_bytes(),
        );
        for triple in parsed {
            let triple = scope_blank_nodes(triple.clone(), &scope[..16])?;
            let key = triple.to_string();
            if !held.triples.contains(&key) && seen.insert(key.clone()) {
                composed.push(Composed {
                    source: source_id.to_string(),
                    key,
                    triple,
                });
            }
        }
    }
    composed.sort_by(|left, right| left.key.cmp(&right.key));
    Ok(composed)
}

fn reject_base_directive(source_id: &str, document: &str, shapes: bool) -> Result<(), String> {
    let has_base = document.lines().any(|line| {
        let statement = line.split('#').next().unwrap_or_default().trim_start();
        let lower = statement.to_ascii_lowercase();
        lower.starts_with("@base")
            || lower
                .strip_prefix("base")
                .is_some_and(|suffix| suffix.chars().next().is_some_and(char::is_whitespace))
    });
    if has_base {
        return Err(format!(
            "{}: source '{source_id}' declares a base IRI",
            if shapes {
                "SHAPES_INVALID"
            } else {
                "ONTOLOGY_INVALID"
            }
        ));
    }
    Ok(())
}

fn validate_imports(source_id: &str, triples: &[Triple], shapes: bool) -> Result<(), String> {
    // Engine-authored modules are an atomic, digest-pinned catalog and may
    // import the engine foundation. Dynamic documents may only name their own
    // declared document IRI; imports are identity assertions and are never
    // dereferenced by composition.
    if source_id.starts_with(medulla_graph_schema_sources::CORE_SOURCE_PREFIX) {
        return Ok(());
    }
    let document_iris: BTreeSet<&str> = triples
        .iter()
        .filter_map(|triple| {
            if triple.predicate.as_str() != RDF_TYPE
                || !matches!(&triple.object, Term::NamedNode(node) if node.as_str() == OWL_ONTOLOGY)
            {
                return None;
            }
            match &triple.subject {
                NamedOrBlankNode::NamedNode(node) => Some(node.as_str()),
                NamedOrBlankNode::BlankNode(_) => None,
            }
        })
        .collect();
    for triple in triples
        .iter()
        .filter(|triple| triple.predicate.as_str() == OWL_IMPORTS)
    {
        let allowed = match &triple.object {
            Term::NamedNode(node) if document_iris.contains(node.as_str()) => true,
            // ConnectorPack admission validates the parent catalog as a
            // server-resolved authority. Preserve that edge in the tenant's
            // composed schema while keeping generic dynamic/admin sources
            // closed over their own declared documents.
            Term::NamedNode(node)
                if !shapes
                    && source_id.starts_with("pack:")
                    && medulla_rdf::pack::is_parent_ontology_iri(node.as_str()) =>
            {
                true
            }
            _ => false,
        };
        if !allowed {
            return Err(format!(
                "{}: source '{source_id}' imports a document outside its own authority",
                if shapes {
                    "SHAPES_INVALID"
                } else {
                    "ONTOLOGY_INVALID"
                }
            ));
        }
    }
    Ok(())
}

fn reject_remote_sparql_service(source_id: &str, triples: &[Triple]) -> Result<(), String> {
    let constraints: BTreeSet<&str> = triples
        .iter()
        .filter_map(|triple| {
            if triple.predicate.as_str() != SH_SPARQL {
                return None;
            }
            match &triple.object {
                Term::BlankNode(node) => Some(node.as_str()),
                _ => None,
            }
        })
        .collect();
    let contains_service = triples.iter().any(|triple| {
        let NamedOrBlankNode::BlankNode(subject) = &triple.subject else {
            return false;
        };
        if !constraints.contains(subject.as_str())
            || !matches!(triple.predicate.as_str(), SH_SELECT | SH_ASK)
        {
            return false;
        }
        matches!(&triple.object, Term::Literal(literal) if has_keyword(literal.value(), "service"))
    });
    if contains_service {
        return Err(format!(
            "SHAPES_INVALID: source '{source_id}' contains a remote SPARQL SERVICE clause"
        ));
    }
    Ok(())
}

fn has_keyword(text: &str, keyword: &str) -> bool {
    text.split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
        .any(|token| token.eq_ignore_ascii_case(keyword))
}

/// Prefix every blank node of `triple` with `scope` so documents cannot share blank nodes.
pub fn scope_blank_nodes(triple: Triple, scope: &str) -> Result<Triple, String> {
    let subject = match triple.subject {
        NamedOrBlankNode::NamedNode(node) => NamedOrBlankNode::NamedNode(node),
        NamedOrBlankNode::BlankNode(node) => NamedOrBlankNode::BlankNode(scoped(node, scope)?),
    };
    let object = match triple.object {
        Term::NamedNode(node) => Term::NamedNode(node),
        Term::Literal(literal) => Term::Literal(literal),
        Term::BlankNode(node) => Term::BlankNode(scoped(node, scope)?),
        // `medulla-rdf/rdf` always turns oxrdf's `rdf-12` on, so a quoted triple is a term.
        Term::Triple(triple) => Term::Triple(Box::new(scope_blank_nodes(*triple, scope)?)),
    };
    Ok(Triple::new(subject, triple.predicate, object))
}

fn scoped(node: BlankNode, scope: &str) -> Result<BlankNode, String> {
    BlankNode::new(format!("s{scope}_{}", node.as_str()))
        .map_err(|error| format!("schema blank-node scoping failed: {error}"))
}

fn validate_named_shape_ownership<'a>(
    shapes: impl Iterator<Item = &'a Composed> + Clone,
) -> Result<(), String> {
    let mut roots: BTreeMap<String, (String, BTreeSet<String>)> = BTreeMap::new();
    let shape_subjects: BTreeSet<String> = shapes
        .clone()
        .filter(|part| is_shape_owning_triple(&part.triple))
        .filter_map(|part| match &part.triple.subject {
            NamedOrBlankNode::NamedNode(node) => Some(node.as_str().to_string()),
            NamedOrBlankNode::BlankNode(_) => None,
        })
        .collect();
    for Composed { source, triple, .. } in shapes {
        let NamedOrBlankNode::NamedNode(subject) = &triple.subject else {
            continue;
        };
        if !shape_subjects.contains(subject.as_str()) {
            continue;
        }
        let entry = roots
            .entry(subject.as_str().to_string())
            .or_insert_with(|| (source.clone(), BTreeSet::new()));
        if entry.0 != *source {
            return Err(format!(
                "SCHEMA_SOURCE_CONFLICT: named shape <{}> is owned by '{}' and '{}'",
                subject.as_str(),
                entry.0,
                source
            ));
        }
        entry.1.insert(triple.to_string());
    }
    Ok(())
}

fn is_shape_owning_triple(triple: &Triple) -> bool {
    (triple.predicate.as_str() == RDF_TYPE
        && matches!(&triple.object, Term::NamedNode(node) if matches!(node.as_str(), SH_NODE_SHAPE | SH_PROPERTY_SHAPE)))
        || SHAPE_OWNING_PREDICATES.contains(&triple.predicate.as_str())
}

fn validate_core_declaration_ownership(sources: &GraphSchemaSources) -> Result<(), String> {
    let core = core_declarations(&sources.core)?;
    for (source_id, source) in &sources.dynamic {
        validate_dynamic_source_ownership(source_id, source, &core)?;
    }
    Ok(())
}

fn core_declarations(
    sources: &BTreeMap<String, GraphSchemaSource>,
) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let mut core = BTreeMap::<String, BTreeSet<String>>::new();
    for (source_id, source) in sources {
        let Some(document) = source.ontology_ttl.as_deref() else {
            continue;
        };
        for triple in medulla_rdf::mapping::parse_turtle_for_composition(document)
            .map_err(|error| format!("ONTOLOGY_INVALID: source '{source_id}': {error}"))?
        {
            if is_named_declaration(&triple) {
                core.entry(triple.subject.to_string())
                    .or_default()
                    .insert(triple.to_string());
            }
        }
    }
    Ok(core)
}

fn validate_dynamic_source_ownership(
    source_id: &str,
    source: &GraphSchemaSource,
    core: &BTreeMap<String, BTreeSet<String>>,
) -> Result<(), String> {
    if matches!(source.origin, SchemaSourceOrigin::Core { .. }) {
        return Err(format!(
            "SCHEMA_SOURCE_CONFLICT: '{source_id}' forges core origin"
        ));
    }
    let Some(document) = source.ontology_ttl.as_deref() else {
        return Ok(());
    };
    let triples = medulla_rdf::mapping::parse_turtle_for_composition(document)
        .map_err(|error| format!("ONTOLOGY_INVALID: source '{source_id}': {error}"))?;
    validate_dynamic_declarations(source_id, core, triples)
}

fn validate_dynamic_declarations(
    source_id: &str,
    core: &BTreeMap<String, BTreeSet<String>>,
    triples: Vec<Triple>,
) -> Result<(), String> {
    for triple in triples {
        if !is_named_declaration(&triple) {
            continue;
        }
        let Some(core_declarations) = core.get(&triple.subject.to_string()) else {
            continue;
        };
        if !core_declarations.contains(&triple.to_string()) {
            return Err(format!(
                "SCHEMA_SOURCE_CONFLICT: source '{source_id}' redefines core term {}",
                triple.subject
            ));
        }
    }
    Ok(())
}

fn is_named_declaration(triple: &Triple) -> bool {
    triple.predicate.as_str() == RDF_TYPE
        && matches!(triple.subject, NamedOrBlankNode::NamedNode(_))
        && matches!(&triple.object, Term::NamedNode(node) if OWL_DECLARATION_OBJECTS.contains(&node.as_str()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use medulla_graph_schema_sources::GraphSchemaSource;
    use medulla_graph_schema_sources::SchemaSourceOrigin;

    fn admin(name: &str, shapes: Option<&str>, ontology: Option<&str>) -> GraphSchemaSource {
        GraphSchemaSource::new(
            SchemaSourceOrigin::Admin {
                name: name.to_string(),
            },
            shapes.map(Arc::from),
            ontology.map(Arc::from),
            0,
        )
        .unwrap()
    }

    #[test]
    fn blank_nodes_are_scoped_per_distinct_document() {
        let mut sources = GraphSchemaSources::default();
        let left = r#"@prefix ex: <http://example/> . ex:A ex:p [ ex:v "left" ] ."#;
        let right = r#"@prefix ex: <http://example/> . ex:B ex:p [ ex:v "right" ] ."#;
        sources
            .attach_dynamic("admin:left".to_string(), admin("left", Some(left), None))
            .unwrap();
        sources
            .attach_dynamic("admin:right".to_string(), admin("right", Some(right), None))
            .unwrap();
        let composed = validate_and_compose(&sources).unwrap();
        // Only the two attached documents' `[ … ]` nodes: the composed shapes also hold
        // the core governance shapes, whose own blank nodes are not under test.
        let attached = ["http://example/A", "http://example/B"];
        let blanks: BTreeSet<String> = composed
            .shapes()
            .iter()
            .filter(|triple| {
                matches!(triple.subject, medulla_rdf::oxrdf::NamedOrBlankNodeRef::NamedNode(node)
                    if attached.contains(&node.as_str()))
            })
            .filter_map(|triple| match &triple.object {
                medulla_rdf::oxrdf::TermRef::BlankNode(node) => Some(node.as_str().to_string()),
                _ => None,
            })
            .collect();
        assert_eq!(blanks.len(), 2);
    }

    #[test]
    fn byte_identical_shape_documents_dedupe_without_conflict() {
        let document = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example/> .
ex:Shape a sh:NodeShape ; sh:property [ sh:path ex:value ] .
"#;
        let mut sources = GraphSchemaSources::default();
        sources
            .attach_dynamic(
                "admin:first".to_string(),
                admin("first", Some(document), None),
            )
            .unwrap();
        sources
            .attach_dynamic(
                "admin:second".to_string(),
                admin("second", Some(document), None),
            )
            .unwrap();
        validate_and_compose(&sources).unwrap();
    }

    #[test]
    fn overlapping_named_shapes_are_rejected() {
        let mut sources = GraphSchemaSources::default();
        let prefix = "@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <http://example/> . ";
        sources
            .attach_dynamic(
                "admin:first".to_string(),
                admin(
                    "first",
                    Some(&format!(
                        "{prefix} ex:Shape a sh:NodeShape ; sh:targetClass ex:A ."
                    )),
                    None,
                ),
            )
            .unwrap();
        sources
            .attach_dynamic(
                "admin:second".to_string(),
                admin(
                    "second",
                    Some(&format!(
                        "{prefix} ex:Shape a sh:NodeShape ; sh:targetClass ex:B ."
                    )),
                    None,
                ),
            )
            .unwrap();
        assert!(validate_and_compose(&sources)
            .unwrap_err()
            .contains("SCHEMA_SOURCE_CONFLICT"));
    }

    #[test]
    fn a_targeted_shape_iri_is_owned_even_without_an_explicit_shape_type() {
        let mut sources = GraphSchemaSources::default();
        let prefixes =
            "@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <http://example/> . ";
        sources
            .attach_dynamic(
                "admin:first".to_string(),
                admin(
                    "first",
                    Some(&format!("{prefixes} ex:Shape sh:targetClass ex:A .")),
                    None,
                ),
            )
            .unwrap();
        sources
            .attach_dynamic(
                "admin:second".to_string(),
                admin(
                    "second",
                    Some(&format!("{prefixes} ex:Shape sh:deactivated true .")),
                    None,
                ),
            )
            .unwrap();
        assert!(validate_and_compose(&sources)
            .unwrap_err()
            .contains("SCHEMA_SOURCE_CONFLICT"));
    }

    #[test]
    fn dynamic_source_cannot_redeclare_a_core_term_differently() {
        let mut sources = GraphSchemaSources::default();
        let ontology = r#"
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix eg: <https://knuckles-team.github.io/ontology/core#> .
eg:Tool a owl:ObjectProperty .
"#;
        sources
            .attach_dynamic(
                "admin:override".to_string(),
                admin("override", None, Some(ontology)),
            )
            .unwrap();
        assert!(validate_and_compose(&sources)
            .unwrap_err()
            .contains("redefines core term"));
    }

    #[test]
    fn dynamic_documents_cannot_choose_a_base_iri() {
        let mut sources = GraphSchemaSources::default();
        sources
            .attach_dynamic(
                "admin:base".to_string(),
                admin(
                    "base",
                    Some("@base <http://example/> . <Shape> <p> <o> ."),
                    None,
                ),
            )
            .unwrap();
        assert!(validate_and_compose(&sources)
            .unwrap_err()
            .contains("SHAPES_INVALID"));
    }

    #[test]
    fn remote_sparql_service_in_a_shape_fails_closed() {
        let mut sources = GraphSchemaSources::default();
        let shapes = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example/> .
ex:Shape a sh:NodeShape ; sh:targetClass ex:Thing ;
  sh:sparql [ sh:select "SELECT $this WHERE { SERVICE <https://remote.invalid/sparql> { $this ?p ?o } }" ] .
"#;
        sources
            .attach_dynamic(
                "admin:service".to_string(),
                admin("service", Some(shapes), None),
            )
            .unwrap();
        let error = validate_and_compose(&sources).unwrap_err();
        assert!(error.contains("SHAPES_INVALID"));
        assert!(error.contains("SERVICE"));
    }

    #[test]
    fn dynamic_import_may_only_name_its_own_document() {
        let mut sources = GraphSchemaSources::default();
        let external = r#"
@prefix owl: <http://www.w3.org/2002/07/owl#> .
<http://example/own> a owl:Ontology ; owl:imports <http://example/other> .
"#;
        sources
            .attach_dynamic(
                "admin:external".to_string(),
                admin("external", None, Some(external)),
            )
            .unwrap();
        assert!(validate_and_compose(&sources)
            .unwrap_err()
            .contains("outside its own authority"));

        let mut self_import = GraphSchemaSources::default();
        let own = r#"
@prefix owl: <http://www.w3.org/2002/07/owl#> .
<http://example/own> a owl:Ontology ; owl:imports <http://example/own> .
"#;
        self_import
            .attach_dynamic("admin:own".to_string(), admin("own", None, Some(own)))
            .unwrap();
        validate_and_compose(&self_import).unwrap();
    }

    #[test]
    fn pack_parent_import_is_retained_in_composed_schema() {
        let mut sources = GraphSchemaSources::default();
        let ontology = r#"
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
<https://example.org/connector> a owl:Ontology ;
    owl:imports <https://knuckles-team.github.io/ontology/core> .
<https://example.org/connector#Ticket> a owl:Class ;
    rdfs:subClassOf <https://knuckles-team.github.io/ontology/core#Event> .
"#;
        let source = GraphSchemaSource::new(
            SchemaSourceOrigin::Pack {
                connector: "example".to_string(),
                record_id: "pack:example:1".to_string(),
                tenant: None,
            },
            None,
            Some(Arc::from(ontology)),
            0,
        )
        .unwrap();
        sources
            .attach_dynamic("pack:example".to_string(), source)
            .unwrap();

        let composed = validate_and_compose(&sources).unwrap();
        assert!(composed.ontology().iter().any(|triple| {
            triple.predicate.as_str() == OWL_IMPORTS
                && matches!(&triple.subject, NamedOrBlankNode::NamedNode(node) if node.as_str() == "https://example.org/connector")
                && matches!(&triple.object, Term::NamedNode(node) if node.as_str() == "https://knuckles-team.github.io/ontology/core")
        }));
        assert!(composed.ontology().iter().any(|triple| {
            triple.predicate.as_str() == RDF_TYPE
                && matches!(&triple.subject, NamedOrBlankNode::NamedNode(node) if node.as_str() == "https://example.org/connector#Ticket")
                && matches!(&triple.object, Term::NamedNode(node) if node.as_str() == "http://www.w3.org/2002/07/owl#Class")
        }));
    }

    #[test]
    fn unsupported_owl_axiom_fails_closed_with_typed_code() {
        let mut sources = GraphSchemaSources::default();
        let unsupported = r#"
@prefix ex: <http://example/> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
ex:parent a owl:ReflexiveProperty .
"#;
        sources
            .attach_dynamic(
                "admin:unsupported".to_string(),
                admin("unsupported", None, Some(unsupported)),
            )
            .unwrap();
        let error = validate_and_compose(&sources).unwrap_err();
        assert!(error.contains("OWL_UNSUPPORTED_CONSTRUCT"));
        assert!(error.contains("ReflexiveProperty"));
    }

    // spec: MEDULLA-SUPPLY-VOCAB-R001.1.2
    #[test]
    fn default_catalog_composes_supply_chain_vocabulary() {
        const SUPPLY_ONTOLOGY: &str = "https://knuckles-team.github.io/ontology/supply_chain";
        const SUPPLIER: &str = "https://knuckles-team.github.io/ontology/core#Supplier";
        const USES_COMPONENT: &str = "https://knuckles-team.github.io/ontology/core#usesComponent";
        const OWL_CLASS: &str = "http://www.w3.org/2002/07/owl#Class";
        const OWL_OBJECT_PROPERTY: &str = "http://www.w3.org/2002/07/owl#ObjectProperty";
        const OWL_PROPERTY_CHAIN: &str = "http://www.w3.org/2002/07/owl#propertyChainAxiom";
        const CATALOG: &str = "https://knuckles-team.github.io/ontology/core";

        let composed = validate_and_compose(&GraphSchemaSources::default()).unwrap();
        let has_type = |subject: &str, object: &str| {
            composed.ontology().iter().any(|triple| {
                triple.predicate.as_str() == RDF_TYPE
                    && matches!(&triple.subject, NamedOrBlankNode::NamedNode(node) if node.as_str() == subject)
                    && matches!(&triple.object, Term::NamedNode(node) if node.as_str() == object)
            })
        };

        assert!(has_type(SUPPLIER, OWL_CLASS));
        assert!(has_type(USES_COMPONENT, OWL_OBJECT_PROPERTY));
        assert!(composed.ontology().iter().any(|triple| {
            triple.predicate.as_str() == OWL_IMPORTS
                && matches!(&triple.subject, NamedOrBlankNode::NamedNode(node) if node.as_str() == CATALOG)
                && matches!(&triple.object, Term::NamedNode(node) if node.as_str() == SUPPLY_ONTOLOGY)
        }));
        assert!(composed.ontology().iter().any(|triple| {
            triple.predicate.as_str() == OWL_PROPERTY_CHAIN
                && matches!(&triple.subject, NamedOrBlankNode::NamedNode(node) if node.as_str() == USES_COMPONENT)
        }));
    }

    #[test]
    fn capability_fixture_retains_the_required_mixed_profile_axioms() {
        let capability = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../medulla-core/ontology/capability-v1.ttl"
        ));
        for required in [
            "owl:minCardinality",
            "owl:inverseOf",
            "owl:SymmetricProperty",
            "owl:TransitiveProperty",
            "owl:propertyChainAxiom",
        ] {
            assert!(capability.contains(required), "missing {required}");
        }
    }

    #[test]
    fn core_foundation_contains_the_complete_migrated_root_axiom_body() {
        let foundation = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../medulla-core/ontology/core-foundation-v1.ttl"
        ));
        let triples = medulla_rdf::mapping::parse_turtle(foundation).unwrap();
        // 880 migrated triples less the two list-cell triples of `:Incident`, which
        // was removed from the Person/Organization/Server/Event disjointness because
        // it is a subclass of `:Event` (EH-356), plus the 8 triples declaring BFO
        // realizable entity and disposition, the category of `:Skill`, plus BFO's
        // `Continuant owl:disjointWith Occurrent` (operator ruling, EH-363); plus 60 for
        // the core connector parent classes (MEDULLA-TYPED-PACKS-R105.3); plus 10 for
        // SourceRecord and OpaqueSourceReference (MEDULLA-TYPED-PACKS-R105.3.1); plus 138 for
        // the world model: BFO material entity and object, the RO/BFO-aligned shared
        // relations, and the shared reference-term / quantity / observation vocabulary.
        // plus 24 for the CQ-CONN chunk 5 core-foundation terms and shapes (MEDULLA-CQ-CONN-R074);
        // plus 15 for the run-scope policy class and its two properties (MEDULLA-IDENTITY-R008.4)
        // and 4 for the pack object-model `:ValueType` term (MEDULLA-TYPED-PACKS-R650.1);
        // plus 1: `:Playbook rdfs:subClassOf :Procedure`, the decision-engine playbook
        // component kind (58788adb4c), on the one existing `:Playbook` declaration.
        // plus 11 rooting every core class in BFO and declaring the transition refusal, 8 for
        // the DMN decision classes, 5 for the `:formalizes` edge, 9 for `:PlatformGoal` with
        // its id property and shape, 20 for the `:Participant` class and record, and 1 for the
        // `:Server` description added with the machine-class cutover; less the 1 `rdfs:range`
        // triple dropped from `:approvedBy`, which now has the one declaration with no range
        // (each user types its own values) and no second declaration in the action module.
        // plus 3 (07315dbe2f): the module header every core module now carries, the English
        // label, the license and the module metadata.
        assert_eq!(triples.len(), 1_195);
        for required in [
            "https://knuckles-team.github.io/ontology/core#Concept",
            "https://knuckles-team.github.io/ontology/core#Evidence",
            "https://knuckles-team.github.io/ontology/core#Tool",
            "https://knuckles-team.github.io/ontology/core#derivedFrom",
            "https://knuckles-team.github.io/ontology/core#validFrom",
        ] {
            assert!(triples.iter().any(|triple| {
                triple.subject.to_string().contains(required)
                    || triple.object.to_string().contains(required)
            }));
        }
        assert!(!foundation.contains("owl:imports"));
        assert!(
            foundation.contains("<https://knuckles-team.github.io/ontology/core> a owl:Ontology")
        );
    }

    #[test]
    fn complete_core_corpus_pins_the_approved_authority_migration_delta() {
        let composed = validate_and_compose(&GraphSchemaSources::default()).unwrap();
        // 12,600 as migrated, less the 10 triples EH-356 removed to make the corpus
        // coherent: module-local domain/range on the shared kg:derivedFrom (sdd,
        // capability) and kg:dependsOn (software) — 6; module-local BFO recategorisation
        // of the core :Skill (a2a) and :LegalEntity (company) — 2; `:Incident` in the
        // AllDisjointClasses list of its own superclass `:Event` — 2. Then +99: the
        // module-local domain/range of 12 other shared properties (and the double domain
        // of infrastructure's :runsOn) moved onto 24 module-local sub-properties. Then
        // +8: BFO realizable entity and disposition, declared for `:Skill`.
        // +1: BFO `Continuant owl:disjointWith Occurrent`. +471: the world model — the
        // life, environment and nutrition modules (145 + 71 + 114), their catalog imports
        // (3) and the foundation's world-model vocabulary (138).
        // +8: infrastructure `:BehaviourObservation` and `:ConformanceViolation` (EH-408/409).
        // +12: `:Deployment` ⊑ `:Workload`, `:K8sService`/`:SwarmService` ⊑ `:Service`
        // (EH-408/410 subsumption binding). +5: `:scheduledBy` (Pod → Workload).
        // +24: the EH-410 feed classes -- identity `:SecurityAuditEvent` and its four
        // subclasses, sdlc `:PipelineRunEvent` (4 triples each), and `:pipelineEventOf` (5).
        // +127: the swarm-topology module (126) and its catalog import (1).
        // +183: the finance module (182, EH-411) and its catalog import (1).
        // +30: the finance asset class, bar-series tick size and volume step, and the
        // analysis-snapshot record (EH-420/EH-421).
        // +9: the skos mappings of the eight trading classes folded from company_infra
        // into finance (EH-517); the fold itself moves triples without adding any.
        // +88: the virtual-graph module -- `core:virtual-graph@1`'s SourceConnection/
        // MetadataContract/VirtualMapping classes and properties plus
        // `core:virtual-graph-shapes@1`'s SHACL shapes (MEDULLA-UNIFIED-DATA-PLANE-R037),
        // and their catalog import.
        // +95: Account/Position (45) and Activity/Lot (50) declarations and
        // properties (MEDULLA-FINANCE-PRIMITIVES-R004.2.1/R004.2.2). The asset-class
        // comment replacement changes content, not the triple count.
        // +8: TaskStep and BestPractice (MEDULLA-ORCH-VOCAB-R001.1/R004.1).
        // +4: the shell-centric task vocabulary -- `swarm:shellCentric`'s
        // declaration, domain, range and comment (MEDULLA-TYPED-PACKS-R066.2).
        // +136: the 19 connector parent classes across the core, software, sdlc,
        // company, infrastructure and supply-chain modules (MEDULLA-TYPED-PACKS-R105.3).
        // +162: the service-operations module and the priority domain
        // union (MEDULLA-TYPED-PACKS-R105.4).
        // +32 (MEDULLA-ORCH-VOCAB-R009.12, R009.13): the RunTrace termination and
        // budget properties.
        // +205: the metadata-catalog module (204, MEDULLA-TYPED-PACKS-R106.1) and its
        // catalog import (1).
        // +1052: the data-platform, IT4IT-delivery, media and retrieval domain
        // modules and their catalog imports (MEDULLA-TYPED-PACKS-R105.6 to R105.9).
        // +236: the registered supply-chain vocabulary, commercial vocabulary,
        // and final catalog integration amendments.
        // +50: the shared data-platform vocabulary (MEDULLA-DATAPLAT-VOCAB-R001.1-.4),
        // plus one catalog import for its registered source.
        // +7: the shared versionOf relation's two module-local constrained
        // sub-properties (the shared predicate itself remains unconstrained).
        // +10: SourceRecord and OpaqueSourceReference (MEDULLA-TYPED-PACKS-R105.3.1),
        // plus one infrastructure ContainerImage → SoftwareComponent edge (R002.2).
        // +5: the orchestration handsOffTo property (MEDULLA-CQ-ORCH-R006.1).
        // +95: the connector-pack ingest vocabulary (94) and its catalog import
        // (MEDULLA-TYPED-PACKS-R101.1).
        // +78: the infrastructure and sdlc_lifecycle vocabulary added by the
        // connector-competency chunk 4 rows (MEDULLA-CQ-CONN, #909).
        // +820: the C1 train's lane vocabularies on top of those (orchestration, finance,
        // connector, data-platform and sdd), net of terms main already defined; the pin is
        // the measured composed count.
        // +536: the C2 train (connector-pack surface, media lane B, data-platform secrets,
        // CQ-CONN chunk 5 and supply-vocab terms), net of terms main already defined; the pin
        // is the measured composed count.
        // +2: catalog imports for connector-seed and virtual-graph.
        // +474: #964 core modules (media +436, commercial +25, supply_chain +9 = +470) plus the
        // media module-local :mediaFileSizeBytes (+5 declared, -1 shared-domain triple = +4).
        // +95: the connector-competency terms (archimate, documentation, infrastructure,
        // process_intelligence) add classes and properties to their modules.
        // +29: the supply-chain fold (#972): commercial :customerLastActivityAt +5,
        // infrastructure :serviceRunsOn +6, supply_chain suppliesService one-direction with
        // :serviceSupplier and :suppliesServiceViaHost +18 (rdflib per-file deltas).
        // +10: media :engagementMetricName and :engagementMetricValue (MEDULLA-MEDIA-VOCAB-R651).
        // +55 (MEDULLA-MEDIA-VOCAB-R001.100.1): the media-tag class and its ten properties.
        // +1: retrieval :ScholarlyPaper rdfs:subClassOf :ResearchPaper
        // (MEDULLA-MEDIA-VOCAB-R002.5.4); the :cites domain and range change in place.
        // -40 +210 (MEDULLA-TYPED-PACKS-R071.2): the 40 `owl:imports <.../core>` edges
        // are removed and 210 module classes gain their `rdfs:subClassOf` core parent.
        // +739: the measured composed count after the re-rooted modules
        // (MEDULLA-TYPED-PACKS-R071.2), the generated decision module's core parents (+4),
        // the nutrition schema.org mappings (+6) and the vocabulary landed since.
        // +1856: the state-machine vocabulary (state-machines-v1.ttl) joins the core corpus.
        // +57 (MEDULLA-IDENTITY-R723): the workstream record class, its properties and the
        // attachedTo session link in identity-v1.ttl.
        // +143 (measured composed delta, 20_674 -> 20_817): the BPMN vocabulary
        // (bpmn-v1.ttl) joins the core corpus and orchestration-v1.ttl gains the BPMN
        // links (39cfe696f); sdd-v1.ttl gains the row-level and SDLC lifecycle axioms
        // (816b4b7d8, ef517a72c). The composed count deduplicates against existing
        // corpus triples, so the raw file deltas (86 + 6 + 156) exceed the delta.
        // +22 (measured composed delta, 20_817 -> 20_839): the placement target
        // vocabulary (placement.ttl) joins the core corpus (MEDULLA-PLACEMENT-R001.5).
        // +91 (MEDULLA-IDENTITY-R023.8): the typed principal metadata vocabulary
        // (identity_metadata.ttl) joins the core corpus.
        // +76 (MEDULLA-DECISION-ENGINE-R174.1): the GenerationCycle machine (five states, four
        // events, four edges) in state-machines-v1.ttl.
        // +48 (MEDULLA-DECISION-ENGINE-R707.1): the FeatureLedger machine (three states, two
        // events, two edges) in state-machines-v1.ttl.
        // +1593 (measured composed delta, 21_054 -> 22_647): the vocabulary the rows of
        // the 2026-11-13 train add (state-machines-v1.ttl machines, harness and
        // orchestration decision vocabulary, virtual-graph and swarm-topology terms), with
        // core:revision declared once (harness) instead of twice.
        // +60 (MEDULLA-TYPED-PACKS-R107.2): the PackRelease machine (four states, three
        // events, three edges) in state-machines-v1.ttl.
        // +1462 (measured composed count, 22_707 -> 24_169 on e7acc0d6c7): the
        // vocabulary of this frozen train: the Decide families and :Playbook (58788adb4c,
        // one declaration since e7acc0d6c7), the explicit state machines and their guard
        // classes (5243ee05ff, 77c9135230, 8672367c18, 66bd834d53, e3b722cb57, 1aaaf3699e),
        // the census and source-sync terms (96f2014fed, 67ed2d3655, c186f8f45a, 0e18c73e41,
        // 9a697e08df) and the metadata-catalog asset families (d7dcd9c6c6, ee27ab98ec).
        // +1 (measured, 24_169 -> 24_170; MEDULLA-ORCH-VOCAB-R010.101): orchestration
        // :PriceTable gains its core parent `rdfs:subClassOf bfo:0000031`
        // (MEDULLA-TYPED-PACKS-R071.2).
        // +12 (MEDULLA-DECISION-ENGINE-R128.8): the four harness-fact datatype properties.
        // +508 (measured, 24_182 -> 24_690 after the 2026-11-20 train landing; per-module
        // composed deltas, which sum exactly):
        // +474 state-machines-v1.ttl: the durable-kernel machines the group reconcile
        // restored (8e8ccd96d0, 623a5bff8e, 82089d8966), net of the DowntimePhase fragment
        // removed in 16a2505b7c (-39): Projection +90 (MEDULLA-DURABLE-KERNEL-R874.16),
        // Semantic +88 (R874.18), ParticipantTransaction +76 (R874.15), Commit +72
        // (R874.2, R874.3), SemanticSourceReconciliation +56 (R874.17), ExactRetirement +52
        // (R874.6), DirectStateInstall +40 (R874.4).
        // +28 metadata_catalog-v1.ttl: the catalog emitter (1428d48173, +5,
        // MEDULLA-TYPED-PACKS-R108.2), the write guard markings (a1d247d269, +15, R108.4)
        // and the inbound mapping annotations (82fb5ceaf9, +8, R110.3, R700.1).
        // +6 the generated decision module: DecideRequest evidence_streams (49170bd1dd,
        // MEDULLA-DECISION-ENGINE-R019.100.1) and StatisticalDecisionRecord
        // retrieval_binding (f4cf39e513, R029.1), three triples each.
        // +18 (measured, 24_690 -> 24_708; MEDULLA-ORCH-VOCAB-R811.10 and
        // MEDULLA-TYPED-PACKS-R105.10.1): the :TransitionRefused class (six triples) and the
        // :TransitionGuard "Guard" alias in state-machines-v1.ttl, and eleven core-foundation
        // classes that had no core parent gain one.
        // +174 (measured delta on 9f7f19ffeb; MEDULLA-TYPED-PACKS-R105.10.2 to R105.10.4):
        // +204 the bpmn, content and connector-seed modules join the parent catalog
        // (their triples, three module headers and three catalog imports); -30 the
        // duplicate class declarations removed when each class keeps one home and
        // the repeated local names merge into the core class.
        // -162 (MEDULLA-DURABLE-KERNEL-R874.21): the :CommitMachine and :ProjectionMachine
        // blocks, which named Rust tables that do not exist, are deleted from
        // state-machines-v1.ttl (rdflib per-file delta).
        // +40 (MEDULLA-DURABLE-KERNEL-R874.10): the :MutationBatchMachine block (two states,
        // one event, one edge) in state-machines-v1.ttl.
        // +90 (MEDULLA-DURABLE-KERNEL-R874.13): the :OutboxDeliveryMachine block (five states,
        // four events, two guards, five edges) in state-machines-v1.ttl.
        // +74 (MEDULLA-DURABLE-KERNEL-R874.14): the :ParentTransactionMachine block (five
        // states, three events, four edges) in state-machines-v1.ttl. The participant
        // machine's four edge ids are renamed E01-E04 to T01-T04 (R874.15), no count change.
        // +15 (MEDULLA-TYPED-PACKS-R108.6): the run trace's `workflow_id`, `workflow_version`
        // and `workflow_content_digest` datatype properties (five triples each) in
        // orchestration-v1.ttl.
        // +7 (MEDULLA-BUSINESS-OPS-R001.10): :incidentOpenedAtMs (five triples) and the
        // :Incident arm of the :priority domain union (two list triples); the shape file
        // is not part of the composed ontology.
        // +7_245 (measured, 24_946 -> 32_191 on the integrated tree): the pin was last set on
        // 3412931e63 and was not re-measured after 07315dbe2f (module metadata, English
        // labels, license, optional identity links, ontology lineage). The changed files
        // account for 183 triples of that commit and +49 of the later edits (state-machines
        // +58, orchestration -7, software -2) by an rdflib per-file count; the rest is the
        // composed corpus's own count, not attributed to a file.
        // +1 (measured, 32_191 -> 32_192; MEDULLA-GEOSPATIAL-R001): the geospatial module
        // joins the catalog's owl:imports list (5d9c686786), and the composed corpus counts
        // one triple per import target. The module's own vocabulary is not a core spec, so
        // none of its lines compose into the default corpus; the same train's dcterms:source
        // -> dcterms:references re-citations are count-neutral predicate swaps.
        // +166 (measured, 32_192 -> 32_358; MEDULLA-GEOSPATIAL-R001): geospatial-v1.ttl is
        // now registered as a core source, so its vocabulary composes into the default
        // corpus; an independent RDF parse of every default core module reads the same +166.
        // +405 (measured, 32_358 -> 32_763), attributed by an RDF parse of every default core
        // module at the commit that set the 32_358 pin (5f411959c6) and at this tree, whose sum
        // is the same +405: +352 link-keys-v1.ttl (41e1d2e501, MEDULLA-CQ-XSRC-R013 to R027),
        // +46 jesus_christ_ethiopian_bible-v1.ttl (e31b79613b, MEDULLA-TYPED-PACKS-R071.2),
        // +5 commercial-v1.ttl (63180d47eb, the late-order flag) and +2 the catalog imports of
        // the two new modules. The class renames of 71e60b8248 are count-neutral.
        // +50 (measured, 32_763 -> 32_813; MEDULLA-CQ-XSRC-R013): the five peer key
        // relationships of link-keys-v1.ttl and their inverses, five triples each.
        // +204: the :ProposalMachine (MEDULLA-SDLC-R017.6), :ProjectModeMachine
        // (MEDULLA-SDLC-R012.8) and :DeliveryAssignmentMachine (MEDULLA-SDLC-R019.7) blocks
        // in state-machines-v1.ttl.
        // +661, an RDF parse of state-machines-v1.ttl by machine:
        // +106 OpenEntries (MEDULLA-DURABLE-KERNEL-R028.2.3), +69 ContentUpgrade (R070.7), +115
        // SourceApproval (MEDULLA-SRC-AUTH-R003.8), +169 PackCatalog (MEDULLA-TYPED-PACKS-R106.10),
        // +67 JoinedImport (R041.6), +101 ReasoningPause (MEDULLA-FEDERATED-QUERY-R004), +24 the
        // edges P09 to P12 of PackProjection (R096.2) and +10 the event Supersede with its edge
        // and the guard class of PackRelease (R107.2).
        // +114 (MEDULLA-DURABLE-KERNEL-R862.20): the :EngineHoldMachine block in
        // state-machines-v1.ttl, by an RDF parse of that file, as for the next four.
        // +98 (MEDULLA-DURABLE-KERNEL-R862.1): the :RestoreRunMachine block.
        // +72 (MEDULLA-DURABLE-KERNEL-R862.18): the :BackupBundleMachine block.
        // +73 (MEDULLA-OBJECT-STORAGE-BACKEND-R002): the :ObjectRootMachine block.
        // +41 (MEDULLA-IDENTITY-R761.1.3): the state, events, guard and edges of
        // :ScheduleMachine_AwaitingOwner.
        // +10 (MEDULLA-TYPED-PACKS-R106.14): cat:usesAsset and cat:notStartable, five triples each.
        // +5 (MEDULLA-TYPED-PACKS-R106.8): the class cat:ResourceAsset.
        assert_eq!(composed.ontology().len(), 34_091);

        let ontology_subjects: BTreeSet<String> = composed
            .ontology()
            .iter()
            .filter(|triple| {
                triple.predicate.as_str() == RDF_TYPE
                    && matches!(&triple.object, Term::NamedNode(node) if node.as_str() == OWL_ONTOLOGY)
            })
            .map(|triple| triple.subject.to_string())
            .collect();
        let imports = composed
            .ontology()
            .iter()
            .filter(|triple| triple.predicate.as_str() == OWL_IMPORTS)
            .count();
        let semantic_axioms = composed
            .ontology()
            .iter()
            .filter(|triple| {
                triple.predicate.as_str() != OWL_IMPORTS
                    && !ontology_subjects.contains(&triple.subject.to_string())
            })
            .count();

        // The former 29-file AU union has 12,671 raw triples. Its cyclic root
        // ontology/catalog metadata is intentionally replaced by the EG-owned
        // `/core` foundation and generated aggregate catalog. Every domain
        // axiom remains in the immutable catalog; only those 71 document-level
        // authority triples change.
        // +1 (MEDULLA-UNIFIED-DATA-PLANE-R037): the virtual-graph module's own
        // `owl:Ontology` header subject (its shapes pack's prefix-declaration
        // subject is not itself one).
        // +1 (MEDULLA-TYPED-PACKS-R106.1): the metadata-catalog module header; +4:
        // the data-platform, IT4IT-delivery, media and retrieval module headers;
        // +1: the shared data-platform vocabulary header.
        // +2: the commercial and newly registered supply-chain module headers.
        // +1: the connector-pack ingest vocabulary header (R101.1).
        // +1: the placement target vocabulary module header (MEDULLA-PLACEMENT-R001.5).
        // +1: the identity metadata module header (MEDULLA-IDENTITY-R023.8).
        // +3: the bpmn, content and connector-seed module headers
        // (MEDULLA-TYPED-PACKS-R105.10.4).
        // +6 (measured, 51 -> 57 on the integrated tree): the module headers the ontology
        // metadata of 07315dbe2f and the later modules (identity links, machine, state machines)
        // add; the pin was not re-measured when they landed.
        // +1: the geospatial module header (MEDULLA-GEOSPATIAL-R001).
        // +2: the link-key (41e1d2e501) and jesus-christ-ethiopian-bible (e31b79613b) module
        // headers.
        assert_eq!(ontology_subjects.len(), 60);
        // +1 (MEDULLA-UNIFIED-DATA-PLANE-R037): the virtual-graph module's own
        // `owl:imports <.../core>`; +6: the service-operations module's five
        // imports and its catalog entry; +5: the metadata-catalog module's four
        // imports and its catalog entry (MEDULLA-TYPED-PACKS-R106.1); +19: the four
        // domain modules and their catalog imports (MEDULLA-TYPED-PACKS-R105.6-R105.9).
        // +6: commercial and supply-chain module imports and catalog entries;
        // +2: the data-platform vocabulary's core and virtual-graph imports;
        // +1: its catalog entry.
        // +2: the connector-pack import and catalog entry (R101.1).
        // +1: the swarm-topology module imports the orchestration module.
        // +3: the C2 train's government-shapes and foundation-shapes imports and the
        // connector-pack shapes companion.
        // +2: the connector-seed and virtual-graph catalog imports.
        // -40 (MEDULLA-TYPED-PACKS-R071.2): no module imports the core document.
        // Measured 81, not 119 - 40: the content module's core import was among
        // the 40 removed, but content is not in the core catalog, so it never
        // reached the composed corpus (-39 composed); and 119 was itself one
        // below the 120 composed imports of that corpus. The composed imports are
        // every `owl:imports` the catalogued modules declare (82 in the shipped
        // files less content's one).
        // +4 (MEDULLA-TYPED-PACKS-R105.10.4): content's retrieval import now reaches the
        // corpus, and the catalog imports bpmn, content and downtime-work.
        // +3 (measured, 85 -> 88 on the integrated tree): the imports those module headers
        // declare.
        // +1 (measured, 88 -> 89; MEDULLA-GEOSPATIAL-R001): the geospatial module joins the
        // catalog's owl:imports list (5d9c686786) — the same event the triple re-pin above
        // attributes; the edge composes as an import triple as well. This pin was set on
        // c00d76a3cc and not re-measured after the geospatial rollup; the test itself only
        // compiles under the shacl feature, which is why no CI leg caught it in between.
        // +2: the catalog imports of the link-key and jesus-christ-ethiopian-bible modules;
        // neither module declares an import of its own.
        assert_eq!(imports, 91);
        // +20 (EH-408/409/410): infrastructure :BehaviourObservation,
        // :ConformanceViolation, :Deployment, :K8sService and :SwarmService,
        // 4 axioms each; +5: the :scheduledBy property. +24 (EH-410): the six feed
        // classes, 4 axioms each; +5: `:pipelineEventOf`. +122: the swarm-topology module.
        // +178: the finance module (EH-411); +30: EH-420/EH-421 finance records.
        // +9: EH-517 trading-class skos mappings.
        // +84: the virtual-graph module (MEDULLA-UNIFIED-DATA-PLANE-R037).
        // +95: the portfolio-accounting declarations above are semantic axioms;
        // the ontology headers and import edges are unchanged.
        // +8: the two orchestration vocabulary class declarations.
        // +4: the shell-centric task vocabulary -- `swarm:shellCentric`'s
        // declaration, domain, range and comment (MEDULLA-TYPED-PACKS-R066.2).
        // +129: the 19 connector parent classes (MEDULLA-TYPED-PACKS-R105.3).
        // +152: the service-operations module (MEDULLA-TYPED-PACKS-R105.4).
        // +32: the RunTrace termination and budget properties (MEDULLA-ORCH-VOCAB-R009.12).
        // +196: the metadata-catalog module (MEDULLA-TYPED-PACKS-R106.1).
        // +1017: the data-platform, IT4IT-delivery, media and retrieval modules;
        // +45: semantic axioms from the shared data-platform vocabulary.
        // +224: semantic axioms from the final commercial/supply-chain catalog.
        // +7: the shared versionOf relation's two module-local constrained
        // sub-properties (the shared predicate itself remains unconstrained).
        // +90: semantic axioms from the connector-pack ingest vocabulary (R101.1).
        // +83: semantic axioms from the connector-competency chunk 4 vocabulary (#909).
        // +819: the same C1 train lane vocabularies, as semantic axioms.
        // +533: the C2 train vocabularies (connector-pack surface, media lane B, secrets,
        // CQ-CONN chunk 5, finance method terms), as semantic axioms.
        // +474: the #964 core modules and :mediaFileSizeBytes, as semantic axioms (see the total pin).
        // +95: the connector-competency terms, all semantic axioms (see the total pin).
        // +29: the #972 supply-chain fold, all semantic axioms (headers and imports unchanged).
        // +10: the two engagement-metric properties (MEDULLA-MEDIA-VOCAB-R651).
        // +55: the media-tag vocabulary, all semantic axioms (MEDULLA-MEDIA-VOCAB-R001.100.1).
        // +1: the :ScholarlyPaper → :ResearchPaper subclass axiom (R002.5.4).
        // +210 (MEDULLA-TYPED-PACKS-R071.2): the core-rooting `rdfs:subClassOf` axioms.
        // +737: the semantic share of the +739 total above (the other 2 are the
        // import edges); headers are unchanged at 150 triples.
        // +57 (MEDULLA-IDENTITY-R723): the workstream record vocabulary, all semantic axioms.
        // +143: the BPMN vocabulary and the SDLC row-level / lifecycle axioms
        // (39cfe696f, 816b4b7d8, ef517a72c), all semantic axioms (see the total pin).
        // +22: the placement target vocabulary (MEDULLA-PLACEMENT-R001.5); of its
        // 22 triples, the 3 module-header metadata triples are not semantic axioms,
        // so +19 here.
        // +88: the identity metadata vocabulary (MEDULLA-IDENTITY-R023.8); of its
        // 91 triples the 3 module-header metadata triples are not semantic axioms.
        // +1715 (measured, 20_693 -> 22_408): the semantic axioms of the 2026-11-13
        // train's vocabulary rows (see the total pin); the total grows less because
        // module-header triples fell.
        // +1522 (measured, 22_408 -> 23_930 on e7acc0d6c7): the semantic axioms of
        // the frozen train's vocabulary (see the total pin). It exceeds the total's
        // +1462 because the triples on the 48 module-header subjects fell from 218 to
        // 158 (imports unchanged at 81).
        // +1: the :PriceTable core-parent axiom (see the total pin).
        // +12 (MEDULLA-DECISION-ENGINE-R128.8): the four harness-fact datatype properties.
        // +508 (measured, 23_943 -> 24_451): the train-landing vocabulary, all semantic
        // axioms (see the total pin; headers stay at 48 subjects and imports at 81).
        // +18: the TransitionRefused class and the core-rooting edges (see the total pin).
        // +162: the three newly catalogued modules less the removed duplicate
        // declarations (MEDULLA-TYPED-PACKS-R105.10.2 to R105.10.4; see the total pin).
        // +52 (MEDULLA-ORCH-VOCAB-R815.6): the IncidentRecord machine's triples.
        // +7_069 (measured, 24_683 -> 31_752 on the integrated tree): the semantic axioms of the
        // vocabulary the integration added since this pin was last measured (see the total pin).
        // +160 (MEDULLA-GEOSPATIAL-R001): the geospatial vocabulary's semantic axioms (its
        // +166 total less the 6 triples on its module-header subject; it adds no import).
        // +391 (the same per-module parse as the total pin): link-keys +346,
        // jesus-christ-ethiopian-bible +40, commercial +5; the rest of the total's +405 is the
        // 12 header triples of the two new modules and their 2 catalog imports.
        // +50 (MEDULLA-CQ-XSRC-R013): the peer key relationships (see the total pin).
        // +865: the state machines of the pin above, +204 and +661.
        // +398: the state machine blocks of the total pin, which add no header and no import.
        // +10: the two properties of agent templates, as in the total pin.
        // +5: the class cat:ResourceAsset, as in the total pin.
        assert_eq!(semantic_axioms, 33_631);

        let count_type = |object: &str| {
            composed
                .ontology()
                .iter()
                .filter(|triple| {
                    triple.predicate.as_str() == RDF_TYPE
                        && matches!(&triple.object, Term::NamedNode(node) if node.as_str() == object)
                })
                .count()
        };
        let count_predicate = |predicate: &str| {
            composed
                .ontology()
                .iter()
                .filter(|triple| triple.predicate.as_str() == predicate)
                .count()
        };
        assert_eq!(
            count_type("http://www.w3.org/2002/07/owl#TransitiveProperty"),
            18
        );
        assert_eq!(
            count_type("http://www.w3.org/2002/07/owl#SymmetricProperty"),
            9
        );
        assert_eq!(
            count_predicate("http://www.w3.org/2002/07/owl#inverseOf"),
            // +1: cat:lineageTo, the inverse of :derivedFrom (MEDULLA-TYPED-PACKS-R106.1).
            // +1: cp:hasContract, the inverse of cp:contractOf (MEDULLA-TYPED-PACKS-R102.1).
            // +2 (#972): :serviceSupplier inverseOf :suppliesService, and the
            // inverse-of-serviceRunsOn step in the suppliesServiceViaHost chain.
            // +2 (41e1d2e501): the link-key module's two named inverse helpers.
            // +5 (MEDULLA-CQ-XSRC-R013): the inverse of each peer key relationship.
            46
        );
        assert_eq!(
            count_predicate("http://www.w3.org/2002/07/owl#propertyChainAxiom"),
            // +1: the registered supply-chain usesComponent property chain.
            // +1: the CQ-CONN chunk 5 property chain.
            // +1 (#972): the suppliesServiceViaHost physical-path chain.
            // +15 (41e1d2e501): the link-key derivation chains, one for each of the thirteen
            // contract properties and one each for :coversService and :aliasOf.
            23
        );
        assert_eq!(
            count_predicate("http://www.w3.org/2002/07/owl#minCardinality"),
            8
        );
        assert_eq!(
            composed
                .ontology()
                .iter()
                .filter(|triple| {
                    triple.predicate.as_str() == "http://www.w3.org/2000/01/rdf-schema#subClassOf"
                        && matches!(&triple.subject, NamedOrBlankNode::NamedNode(_))
                        && matches!(&triple.object, Term::NamedNode(_))
                })
                .count(),
            // +5 (EH-408/409/410): the five infrastructure classes above; +6 (EH-410):
            // the security-audit and pipeline-event feed classes; +25: swarm topology.
            // +9: finance (EH-411); +1: EH-420/EH-421.
            // +4: Account, Position, Activity and Lot specialize BFO GDC.
            // +2: TaskStep specializes Entity; BestPractice specializes DevelopmentStandard.
            // +18: the connector parent classes (MEDULLA-TYPED-PACKS-R105.3).
            // +18: the service-operations classes and alignments (MEDULLA-TYPED-PACKS-R105.4).
            // +31: the metadata-catalog classes and their EG core and W3C parents
            // (MEDULLA-TYPED-PACKS-R106.1).
            // +105: the data-platform, IT4IT-delivery, media and retrieval classes;
            // +1: the data-platform StoreMapping subclass edge.
            // +9: the commercial and registered supply-chain class placements;
            // +2: SourceRecord and OpaqueSourceReference; +1: ContainerImage's
            // SoftwareComponent parent (MEDULLA-TYPED-PACKS-R105.3.1/R002.2).
            // +3: the connector-pack ingest vocabulary subclass edges (R101.1).
            // +2: the connector-competency chunk 4 vocabulary (#909).
            // +22: the C1 train's lane vocabulary classes.
            // +22: the C2 train's connector-pack surface, media lane B, secret-metadata and
            // CQ-CONN chunk 5 classes.
            // +26: the #964 class placements (media +24, commercial +1, supply-chain +1).
            // +7: the connector-competency class placements (archimate, documentation,
            // infrastructure, process-intelligence).
            // +1: :MediaTag specializes :Observation (MEDULLA-MEDIA-VOCAB-R001.100.1).
            // +230 (measured): the 210 core-rooting edges of MEDULLA-TYPED-PACKS-R071.2
            // and 20 named placements in the vocabulary of the +739 total above
            // (the decision module's core parents among them).
            // +90 (measured): the state-machine vocabulary's class edges (MEDULLA-ORCH-VOCAB-R811.1).
            // +1: the workstream record class edge (MEDULLA-IDENTITY-R723).
            // +10 (measured): the BPMN vocabulary and the SDLC row-level / lifecycle
            // class edges (39cfe696f, 816b4b7d8, ef517a72c); the raw file additions
            // (+17 and +11) deduplicate against existing corpus edges.
            // +1: placement:Target's kg:DomainEntity edge (MEDULLA-PLACEMENT-R001.5).
            // +3: the three identity metadata classes' kg:DomainEntity edges
            // (MEDULLA-IDENTITY-R023.8).
            // +117 (measured, 1067 -> 1184): the named subclass axioms of the
            // 2026-11-13 train's vocabulary rows.
            // +131 (measured, 1184 -> 1315 on e7acc0d6c7): the named subclass axioms of
            // the frozen train's vocabulary (see the total pin for the commits).
            // +1 (measured, 1315 -> 1316): :PriceTable rdfs:subClassOf bfo:0000031
            // (MEDULLA-ORCH-VOCAB-R010.101; see the total pin).
            // +42 (measured, 1316 -> 1358): six named subclass axioms for each of the
            // seven restored durable-kernel machines' State, TerminalState, Transition,
            // Event and Guard classes (see the total pin).
            // +12 (measured, 1358 -> 1370): :TransitionRefused rdfs:subClassOf :RefusalCode
            // and the eleven core-rooting edges of MEDULLA-TYPED-PACKS-R105.10.1.
            // +22 (measured delta on 9f7f19ffeb): +31 the bpmn, content and
            // connector-seed subclass axioms (R105.10.4); -9 the duplicate parents
            // dropped by one home per class and the merges (R105.10.2, R105.10.3).
            // +6 (MEDULLA-ORCH-VOCAB-R815.6): the IncidentRecord machine's State,
            // TerminalState (two parents), Transition, Event and Guard classes.
            // +425 (measured, 1398 -> 1823), attributed by parsing every default core ontology
            // module at the commit that set the 1398 pin (db7f6003ef) and at this tree:
            // +57: the pin was already short at db7f6003ef (an independent RDF parse reads 1451
            // there and 1819 here against the engine's 1823, so the parse is short by 4: 1455
            // there). +368 since: the canonical machine vocabulary, state-machines-v1.ttl
            // +235 (39 machines, six class edges each, plus one record class;
            // MEDULLA-ORCH-VOCAB-R811.1),
            // business_ops +33 (a module new since the pin), orchestration +23, bpmn +17,
            // metadata_catalog +13, machine +13 (new), infrastructure +9, dmn +7 (new), and 18
            // across worldview, software, core-foundation, action, media, downtime_work,
            // placement, connector_seed, finance and sdd-spec. No class gained its parent
            // twice: the composed set is deduplicated, and no new edge is declared in two
            // modules.
            // +20 (MEDULLA-GEOSPATIAL-R001): the geospatial classes' named core and BFO parents
            // (the independent parse reads 1819 -> 1839, the same +20).
            // +12 (the same parse, 1839 -> 1851): the ten jesus-christ-ethiopian-bible classes
            // (e31b79613b) and the link-key module's two (41e1d2e501).
            // +37: six named subclass axioms for each of the six new state machines and the guard
            // class of PackRelease (see the total pin).
            // +18: six for each of the three machines of the total pin's +204.
            // +24 (MEDULLA-ORCH-VOCAB-R811.1): six class edges for each of the four machines
            // of a backup bundle, a restore, a held engine and an object root.
            // +2 (MEDULLA-TYPED-PACKS-R106.8): cat:ResourceAsset is an asset and a document.
            1936
        );
    }

    /// EH-356: the shipped corpus must be coherent under the EL/RL reasoner itself —
    /// consistent, with no unsatisfiable named class — not only under whichever engine
    /// the compose gate routes to. The EL/RL completion once derived
    /// `BFO:Entity ⊑ kg:Code` from this corpus (an unsound range rule) and collapsed the
    /// root class, and the corpus itself carried five genuinely unsatisfiable classes.
    // spec: MEDULLA-FEDERATED-QUERY-R011
    #[test]
    fn shipped_core_corpus_is_coherent_under_the_el_rl_reasoner() {
        let composed = validate_and_compose(&GraphSchemaSources::default()).unwrap();
        let classification =
            medulla_reasoner::owl::Reasoner::from_triples(composed.ontology()).classify();
        assert!(
            classification.unsatisfiable.is_empty(),
            "unsatisfiable named classes: {:?}",
            classification.unsatisfiable
        );
        assert!(classification.consistent);
        let entity = "<http://purl.obolibrary.org/obo/BFO_0000001>";
        assert_eq!(
            classification.subsumers[entity],
            BTreeSet::from([
                entity.to_string(),
                "<http://www.w3.org/2002/07/owl#Thing>".to_string()
            ]),
            "the BFO root must subsume nothing but itself and owl:Thing"
        );
        // Operator ruling 2026-09-22: a skill is a capacity its bearer can realize — a
        // BFO disposition (a specifically dependent continuant), not an independent
        // continuant and not an information artifact.
        let skill =
            &classification.subsumers["<https://knuckles-team.github.io/ontology/core#Skill>"];
        let bfo = |id: &str| format!("<http://purl.obolibrary.org/obo/BFO_{id}>");
        assert!(
            skill.contains(&bfo("0000016")),
            "Skill ⊑ disposition: {skill:?}"
        );
        assert!(skill.contains(&bfo("0000020")));
        assert!(!skill.contains(&bfo("0000004")));
        assert!(!skill.contains(&bfo("0000031")));
    }

    /// A module must not constrain a shared property: OWL intersects every
    /// `rdfs:domain`/`rdfs:range` a property carries, so two modules' different
    /// meanings of one property type every edge as both (EH-356 found
    /// `derivedFrom`/`dependsOn`; twelve more were moved to module-local
    /// sub-properties). Each property's domain and range come from ONE core document.
    #[test]
    fn no_property_is_constrained_by_two_core_modules() {
        const DOMAIN: &str = "http://www.w3.org/2000/01/rdf-schema#domain";
        const RANGE: &str = "http://www.w3.org/2000/01/rdf-schema#range";
        let sources = GraphSchemaSources::default();
        let mut constrained_by: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for (source_id, document) in sources.ontologies() {
            for triple in medulla_rdf::mapping::parse_turtle(document).unwrap() {
                if matches!(triple.predicate.as_str(), DOMAIN | RANGE) {
                    constrained_by
                        .entry(triple.subject.to_string())
                        .or_default()
                        .insert(source_id);
                }
            }
        }
        let shared: Vec<_> = constrained_by
            .iter()
            .filter(|(_, modules)| modules.len() > 1)
            .collect();
        assert!(shared.is_empty(), "{shared:?}");
    }

    #[test]
    fn governance_core_slice_is_exactly_four_shapes_and_57_triples() {
        let document = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../medulla-core/ontology/governance-core-v1.shapes.ttl"
        ));
        let triples = medulla_rdf::mapping::parse_turtle(document).unwrap();
        assert_eq!(triples.len(), 57);
        let roots: BTreeSet<String> = triples
            .iter()
            .filter(|triple| {
                triple.predicate.as_str() == RDF_TYPE
                    && matches!(&triple.object, Term::NamedNode(node) if node.as_str() == SH_NODE_SHAPE)
            })
            .filter_map(|triple| match &triple.subject {
                NamedOrBlankNode::NamedNode(node) => Some(node.as_str().to_string()),
                NamedOrBlankNode::BlankNode(_) => None,
            })
            .collect();
        assert_eq!(roots.len(), 4);
        assert!(roots.iter().all(|root| matches!(
            root.rsplit('#').next(),
            Some("ADRShape" | "CapabilityShape" | "PolicyShape" | "ToolShape")
        )));
        let blank_nodes: BTreeSet<String> = triples
            .iter()
            .flat_map(|triple| {
                let subject = match &triple.subject {
                    NamedOrBlankNode::BlankNode(node) => Some(node.as_str().to_string()),
                    NamedOrBlankNode::NamedNode(_) => None,
                };
                let object = match &triple.object {
                    Term::BlankNode(node) => Some(node.as_str().to_string()),
                    _ => None,
                };
                subject.into_iter().chain(object)
            })
            .collect();
        assert_eq!(blank_nodes.len(), 8);
    }
}
