//! Ontology-validated admission of an `Ontology` facts batch (MEDULLA-INGEST-WORKER-R921.2,
//! R921.3, R921.4).
//!
//! The pure core of admission. Each fact of the batch is checked against the closed vocabulary of
//! the admitted ontology and becomes candidate triples ([`closed_vocabulary`]). The candidates are
//! then validated together, by the one SHACL check and the one reasoner consistency check the
//! engine already has ([`validate_candidates`]). A fact that fails any step is a typed rejection;
//! existing data always wins a conflict, and a rejected fact writes no triple.

use std::collections::{BTreeMap, BTreeSet};

use medulla_ingestion_types::extracted_fact::{
    CandidateVerdict, ExtractedFact, ExtractionProvenance, ObjectKind, RejectReason, TripleWire,
};
use medulla_rdf::oxrdf::{Graph, Literal, NamedNode, NamedOrBlankNode, Term, Triple};
use medulla_reasoner::owl::DerivationBudget;
use medulla_reasoner::tableau::inconsistency_witness_within;
use medulla_shacl::policy::IcvPolicy;
use medulla_types::ontology_base::CORE_NAMESPACE;
use medulla_types_contract::contract::Digest256;

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
const RDFS_DOMAIN: &str = "http://www.w3.org/2000/01/rdf-schema#domain";
const RDFS_RANGE: &str = "http://www.w3.org/2000/01/rdf-schema#range";
const OWL_CLASS: &str = "http://www.w3.org/2002/07/owl#Class";
const OWL_OBJECT_PROPERTY: &str = "http://www.w3.org/2002/07/owl#ObjectProperty";
const OWL_DATATYPE_PROPERTY: &str = "http://www.w3.org/2002/07/owl#DatatypeProperty";
const XSD: &str = "http://www.w3.org/2001/XMLSchema#";

/// The kind of a declared property.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PropertyKind {
    Object,
    Datatype,
}

#[derive(Clone, Debug)]
struct Property {
    iri: String,
    kind: PropertyKind,
    domain: Option<String>,
    range: Option<String>,
}

/// The closed vocabulary of the admitted ontology: its classes and properties, by IRI and by
/// local name (the way `GroundingCache` resolves a predicate).
#[derive(Clone, Debug, Default)]
pub struct Vocabulary {
    classes: BTreeSet<String>,
    class_names: BTreeMap<String, String>,
    class_labels: BTreeMap<String, String>,
    properties: BTreeMap<String, Property>,
    property_names: BTreeMap<String, String>,
}

fn local_name(iri: &str) -> &str {
    iri.rsplit(['#', '/']).next().unwrap_or(iri)
}

fn named(iri: &str) -> Result<NamedNode, String> {
    NamedNode::new(iri).map_err(|error| format!("`{iri}` is not an IRI: {error}"))
}

impl Vocabulary {
    /// Read the vocabulary out of the ontology triples.
    pub fn from_triples(triples: &[Triple]) -> Self {
        let mut vocabulary = Self::default();
        let mut kinds: BTreeMap<String, PropertyKind> = BTreeMap::new();
        let mut domains: BTreeMap<String, String> = BTreeMap::new();
        let mut ranges: BTreeMap<String, String> = BTreeMap::new();
        for triple in triples {
            let NamedOrBlankNode::NamedNode(subject) = &triple.subject else {
                continue;
            };
            let subject = subject.as_str().to_string();
            match (triple.predicate.as_str(), &triple.object) {
                (RDF_TYPE, Term::NamedNode(kind)) => match kind.as_str() {
                    OWL_CLASS => {
                        vocabulary.classes.insert(subject);
                    }
                    OWL_OBJECT_PROPERTY => {
                        kinds.insert(subject, PropertyKind::Object);
                    }
                    OWL_DATATYPE_PROPERTY => {
                        kinds.insert(subject, PropertyKind::Datatype);
                    }
                    _ => {}
                },
                (RDFS_DOMAIN, Term::NamedNode(class)) => {
                    domains.insert(subject, class.as_str().to_string());
                }
                (RDFS_RANGE, Term::NamedNode(class)) => {
                    ranges.insert(subject, class.as_str().to_string());
                }
                (RDFS_LABEL, Term::Literal(label)) => {
                    vocabulary
                        .class_labels
                        .entry(label.value().to_string())
                        .or_insert(subject);
                }
                _ => {}
            }
        }
        // A label names a class only when the label's subject is a class.
        let classes = vocabulary.classes.clone();
        vocabulary
            .class_labels
            .retain(|_, iri| classes.contains(iri));
        for class in &vocabulary.classes {
            vocabulary
                .class_names
                .entry(local_name(class).to_string())
                .or_insert_with(|| class.clone());
        }
        for (iri, kind) in kinds {
            vocabulary
                .property_names
                .entry(local_name(&iri).to_string())
                .or_insert_with(|| iri.clone());
            vocabulary.properties.insert(
                iri.clone(),
                Property {
                    domain: domains.get(&iri).cloned(),
                    range: ranges.get(&iri).cloned(),
                    iri,
                    kind,
                },
            );
        }
        vocabulary
    }

    /// Whether the ontology declares any class or property.
    pub fn is_empty(&self) -> bool {
        self.classes.is_empty() && self.properties.is_empty()
    }

    fn class(&self, term: &str) -> Option<&str> {
        let term = term.trim();
        if self.classes.contains(term) {
            return self.classes.get(term).map(String::as_str);
        }
        self.class_names
            .get(term)
            .or_else(|| self.class_labels.get(term))
            .map(String::as_str)
    }

    fn property(&self, term: &str) -> Option<&Property> {
        let term = term.trim();
        self.properties.get(term).or_else(|| {
            self.property_names
                .get(term)
                .and_then(|iri| self.properties.get(iri))
        })
    }
}

/// The held neighbourhood of the nodes the candidates touch.
#[derive(Default)]
pub struct FocusRead {
    /// The held triples of the focus nodes, one hop out and in.
    pub base: Graph,
    /// The materialized entailments of the focus nodes.
    pub inferred: Vec<Triple>,
}

/// Everything admission reads. It is built once per batch by the caller.
pub struct OntologyContext<'a> {
    /// The tenant, for entity identity.
    pub tenant: &'a str,
    /// The admitted ontology (the tenant ontology, or the proposal of a staging graph).
    pub ontology: &'a [Triple],
    /// The vocabulary read from `ontology`.
    pub vocabulary: &'a Vocabulary,
    /// The shapes the candidates must satisfy; none means no shape.
    pub policy: Option<&'a IcvPolicy>,
    /// Reads the held triples and entailments of the focus nodes (bare IRIs).
    pub focus: &'a dyn Fn(&[String]) -> Result<FocusRead, String>,
    /// The entity resolver (MEDULLA-UNIFIED-DATA-PLANE-R030.6): the IRI of a mention of a class,
    /// or none to take the hashed core-namespace IRI.
    pub resolve: &'a dyn Fn(&str, &str) -> Option<String>,
    /// Most shape-check rounds (`ingest.admission_max_rounds`).
    pub max_rounds: u32,
    /// The consistency budget in steps (`ingest.admission_reasoning_steps`).
    pub reasoning_steps: u64,
}

/// One candidate: a fact with its triples.
#[derive(Clone, Debug)]
struct Candidate {
    index: usize,
    confidence: f64,
    /// Every triple the candidate adds, the property triple last.
    triples: Vec<Triple>,
}

/// The verdict of every fact of the batch, in batch order.
#[derive(Debug, Default)]
pub struct AdmissionOutcome {
    /// One verdict per input fact.
    pub verdicts: Vec<CandidateVerdict>,
}

impl AdmissionOutcome {
    /// The admitted triples of fact `index`.
    pub fn admitted(&self, index: usize) -> Option<&[TripleWire]> {
        match self.verdicts.get(index)? {
            CandidateVerdict::Admitted { triples } => Some(triples),
            CandidateVerdict::Rejected { .. } => None,
        }
    }
}

/// The default entity identity of a mention (MEDULLA-INGEST-WORKER-R921.4): the core-namespace IRI
/// hashed from the tenant, the class and the normalized label. A resolver that finds no held entity
/// for a mention returns `None` and the admission takes this IRI, so the hashed identity is the
/// default of every resolver, including the candidate-source resolver of
/// MEDULLA-UNIFIED-DATA-PLANE-R030.6.
pub fn hashed_entity_iri(tenant: &str, class: &str, label: &str) -> Result<String, String> {
    let normalized = medulla_index_types::entity_resolution::normalize_name(label);
    let digest = Digest256::framed(
        b"eg/entity",
        &[tenant.as_bytes(), class.as_bytes(), normalized.as_bytes()],
    )?;
    Ok(format!("{CORE_NAMESPACE}entity-{}", digest.to_hex()))
}

/// The default entity resolver of an `Ontology` batch (MEDULLA-INGEST-WORKER-R921.4): every mention
/// of one normalized label names one individual, whatever class each mention gives it, and the
/// individual's identity is the hashed identity of the first class the label was mentioned with.
/// A later mention that types the same individual with a disjoint class therefore reaches the
/// consistency check instead of becoming a second, unrelated entity. It is the `resolve` closure
/// of [`OntologyContext`]; a candidate-source resolver (MEDULLA-UNIFIED-DATA-PLANE-R030.6) takes the
/// same two arguments and returns `None` for a mention it does not find, which leaves this one.
pub struct LabelResolver {
    tenant: String,
    first_class: std::sync::Mutex<BTreeMap<String, String>>,
}

impl LabelResolver {
    pub fn new(tenant: &str) -> Self {
        Self {
            tenant: tenant.to_string(),
            first_class: std::sync::Mutex::new(BTreeMap::new()),
        }
    }

    /// The IRI of the individual `label` names, or `None` when the identity cannot be derived.
    pub fn resolve(&self, class: &str, label: &str) -> Option<String> {
        let key = medulla_index_types::entity_resolution::normalize_name(label);
        let mut seen = self.first_class.lock().ok()?;
        let first = seen.entry(key).or_insert_with(|| class.to_string());
        hashed_entity_iri(&self.tenant, first, label).ok()
    }
}

fn entity_iri(ctx: &OntologyContext<'_>, class: &str, label: &str) -> Result<NamedNode, String> {
    match (ctx.resolve)(class, label) {
        Some(iri) => named(&iri),
        None => named(&hashed_entity_iri(ctx.tenant, class, label)?),
    }
}

/// Parse `value` as the XSD `datatype`; the literal on success.
fn typed_literal(datatype: &str, value: &str) -> Option<Literal> {
    let local = datatype.strip_prefix(XSD)?;
    let text = value.trim();
    let valid = match local {
        "string" => true,
        "integer" => {
            let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
        }
        "decimal" => {
            let body = text.strip_prefix(['+', '-']).unwrap_or(text);
            let mut parts = body.splitn(2, '.');
            let whole = parts.next().unwrap_or("");
            let fraction = parts.next();
            (!whole.is_empty() || fraction.is_some_and(|f| !f.is_empty()))
                && whole.bytes().all(|b| b.is_ascii_digit())
                && fraction.is_none_or(|f| f.bytes().all(|b| b.is_ascii_digit()))
        }
        "double" => text
            .parse::<f64>()
            .is_ok_and(|number| number.is_finite() || matches!(text, "INF" | "-INF" | "NaN")),
        "boolean" => matches!(text, "true" | "false" | "1" | "0"),
        "date" => valid_date(text),
        "dateTime" => {
            let (date, time) = text.split_once('T').unwrap_or(("", ""));
            valid_date(date) && valid_time(time)
        }
        _ => return None,
    };
    if !valid {
        return None;
    }
    Some(if local == "string" {
        Literal::new_simple_literal(value)
    } else {
        Literal::new_typed_literal(text, NamedNode::new_unchecked(datatype))
    })
}

fn valid_date(text: &str) -> bool {
    let mut parts = text.splitn(3, '-');
    let (Some(year), Some(month), Some(day)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let number =
        |part: &str, width: usize| part.len() == width && part.bytes().all(|b| b.is_ascii_digit());
    if !(number(year, 4) && number(month, 2) && number(day, 2)) {
        return false;
    }
    let (month, day): (u32, u32) = (month.parse().unwrap_or(0), day.parse().unwrap_or(0));
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

fn valid_time(text: &str) -> bool {
    let body = text.trim_end_matches('Z');
    let body = body
        .rsplit_once(['+', '-'])
        .filter(|(clock, _)| clock.len() >= 8)
        .map_or(body, |(clock, _)| clock);
    let mut parts = body.splitn(3, ':');
    let (Some(hour), Some(minute), Some(second)) = (parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let hour: u32 = hour.parse().unwrap_or(99);
    let minute: u32 = minute.parse().unwrap_or(99);
    let second: f64 = second.parse().unwrap_or(99.0);
    hour < 24 && minute < 60 && (0.0..61.0).contains(&second)
}

fn iri_text(node: &NamedOrBlankNode) -> String {
    match node {
        NamedOrBlankNode::NamedNode(named) => named.as_str().to_string(),
        NamedOrBlankNode::BlankNode(blank) => format!("_:{}", blank.as_str()),
    }
}

/// The closed-vocabulary check and entity typing of one fact (MEDULLA-INGEST-WORKER-R921.2).
fn closed_vocabulary(
    ctx: &OntologyContext<'_>,
    index: usize,
    fact: &ExtractedFact,
) -> Result<Candidate, RejectReason> {
    let internal = |error: String| RejectReason::OutOfOntology { term: error };
    let vocabulary = ctx.vocabulary;
    let property =
        vocabulary
            .property(&fact.predicate)
            .ok_or_else(|| RejectReason::OutOfOntology {
                term: fact.predicate.clone(),
            })?;
    let class_of = |given: &Option<String>, declared: Option<&String>| match given {
        Some(term) => vocabulary
            .class(term)
            .map(str::to_string)
            .ok_or_else(|| RejectReason::OutOfOntology { term: term.clone() }),
        None => declared
            .and_then(|iri| vocabulary.class(iri).map(str::to_string))
            .ok_or(RejectReason::Ungrounded),
    };
    let subject_class = class_of(&fact.subject_class, property.domain.as_ref())?;
    let mut triples = Vec::new();
    let subject = entity_iri(ctx, &subject_class, &fact.subject).map_err(internal)?;
    let label = |node: &NamedNode, text: &str| {
        Triple::new(
            node.clone(),
            NamedNode::new_unchecked(RDFS_LABEL),
            Literal::new_simple_literal(text),
        )
    };
    let typing = |node: &NamedNode, class: &str| {
        Triple::new(
            node.clone(),
            NamedNode::new_unchecked(RDF_TYPE),
            NamedNode::new_unchecked(class),
        )
    };
    triples.push(typing(&subject, &subject_class));
    triples.push(label(&subject, fact.subject.trim()));
    let predicate = NamedNode::new_unchecked(property.iri.as_str());
    let main = match (property.kind, &fact.object_kind) {
        (PropertyKind::Object, ObjectKind::Entity) => {
            let object_class = class_of(&fact.object_class, property.range.as_ref())?;
            let object = entity_iri(ctx, &object_class, &fact.object).map_err(internal)?;
            triples.push(typing(&object, &object_class));
            triples.push(label(&object, fact.object.trim()));
            Triple::new(subject, predicate, object)
        }
        (PropertyKind::Object, ObjectKind::Literal { datatype }) => {
            return Err(RejectReason::DatatypeInvalid {
                datatype: datatype.clone(),
                value: fact.object.clone(),
            });
        }
        (PropertyKind::Datatype, kind) => {
            let datatype = match kind {
                ObjectKind::Literal { datatype } => datatype.clone(),
                ObjectKind::Entity => property
                    .range
                    .clone()
                    .filter(|range| range.starts_with(XSD))
                    .unwrap_or_else(|| format!("{XSD}string")),
            };
            let literal = typed_literal(&datatype, &fact.object).ok_or_else(|| {
                RejectReason::DatatypeInvalid {
                    datatype: datatype.clone(),
                    value: fact.object.clone(),
                }
            })?;
            Triple::new(subject, predicate, literal)
        }
    };
    triples.push(main);
    Ok(Candidate {
        index,
        confidence: fact.confidence,
        triples,
    })
}

fn wire(triple: &Triple) -> TripleWire {
    let subject = iri_text(&triple.subject);
    let predicate = triple.predicate.as_str().to_string();
    match &triple.object {
        Term::Literal(literal) => TripleWire {
            subject,
            predicate,
            object: literal.value().to_string(),
            datatype: Some(literal.datatype().as_str().to_string()),
        },
        Term::NamedNode(object) => TripleWire {
            subject,
            predicate,
            object: object.as_str().to_string(),
            datatype: None,
        },
        other => TripleWire {
            subject,
            predicate,
            object: other.to_string(),
            datatype: None,
        },
    }
}

fn mentions(triple: &Triple, focus: &str) -> bool {
    iri_text(&triple.subject) == focus
        || matches!(&triple.object, Term::NamedNode(object) if object.as_str() == focus)
}

fn bare(term: &str) -> &str {
    term.trim_matches(['<', '>'])
}

/// Of `blamed` (indexes into `candidates`), the one a conflict rejects: the lowest confidence, and
/// on a tie the later one in batch order.
fn loser(candidates: &[Candidate], blamed: &[usize]) -> Option<usize> {
    blamed.iter().copied().min_by(|a, b| {
        candidates[*a]
            .confidence
            .total_cmp(&candidates[*b].confidence)
            .then_with(|| candidates[*b].index.cmp(&candidates[*a].index))
    })
}

/// The candidate a consistency conflict rejects (MEDULLA-INGEST-WORKER-R921.3). The witness is
/// the least individual of the first inconsistent component, not the individual that clashes,
/// so the candidate that names it is not necessarily the one at fault. The candidates are
/// tried newest first (batch order, deterministic): the first whose removal restores the
/// component is the one rejected. A removal restores it when the check then finds no
/// inconsistency, or finds one on an individual the removed candidate does not name (another
/// component). Removing a candidate that merely deletes the witness from the component leaves
/// the component inconsistent and is not a restoration. When no single removal restores
/// consistency (the conflict needs two), the newest candidate naming the witness, else the
/// newest candidate, is rejected, as before. Cost: at most one bounded reasoning run per
/// surviving candidate for each rejection.
fn restoring_candidate<E>(
    candidates: &[Candidate],
    surviving: &[usize],
    witness: &str,
    mut without: impl FnMut(usize) -> Result<Option<String>, E>,
) -> Option<usize> {
    let mut newest_first: Vec<usize> = surviving.to_vec();
    newest_first.sort_by_key(|position| std::cmp::Reverse(candidates[*position].index));
    for position in &newest_first {
        let restored = match without(*position) {
            Ok(None) => true,
            Ok(Some(remaining)) => {
                let remaining = bare(&remaining);
                remaining != witness
                    && !candidates[*position]
                        .triples
                        .iter()
                        .any(|triple| mentions(triple, remaining))
            }
            Err(_) => false,
        };
        if restored {
            return Some(*position);
        }
    }
    newest_first
        .iter()
        .copied()
        .find(|position| {
            candidates[*position]
                .triples
                .iter()
                .any(|triple| mentions(triple, witness))
        })
        .or_else(|| newest_first.first().copied())
}

/// The positions of the candidates not in `rejected`.
fn alive(candidates: &[Candidate], rejected: &BTreeMap<usize, RejectReason>) -> Vec<usize> {
    (0..candidates.len())
        .filter(|position| !rejected.contains_key(&candidates[*position].index))
        .collect()
}

/// The surviving candidates a violation is put on: those with a triple on its focus node and
/// path, else those that name its focus node. Empty when no candidate names the node, as for a
/// shape that reaches the candidate over several hops.
fn blamed_for(
    candidates: &[Candidate],
    surviving: &[usize],
    node: &str,
    path: Option<&str>,
) -> Vec<usize> {
    let carrying = |path: Option<&str>| -> Vec<usize> {
        surviving
            .iter()
            .copied()
            .filter(|position| {
                candidates[*position].triples.iter().any(|triple| {
                    mentions(triple, node)
                        && path.is_none_or(|path| triple.predicate.as_str() == path)
                })
            })
            .collect()
    };
    let on_path = carrying(path);
    if on_path.is_empty() {
        carrying(None)
    } else {
        on_path
    }
}

/// One shape violation the surviving candidates introduce.
struct Introduced {
    /// The bare IRI of the focus node.
    node: String,
    /// The bare path, when the violated shape has one.
    path: Option<String>,
    reason: RejectReason,
}

/// The shape violations the candidates at `surviving` introduce over the held data.
fn introduced_violations(
    policy: &IcvPolicy,
    focus: &FocusRead,
    candidates: &[Candidate],
    surviving: &[usize],
) -> Result<Vec<Introduced>, String> {
    let additions: Vec<Triple> = surviving
        .iter()
        .flat_map(|position| candidates[*position].triples.iter().cloned())
        .collect();
    let check = policy
        .check_with_inferences(&focus.base, &additions, &[], &focus.inferred)
        .map_err(|error| format!("shape check failed: {error}"))?;
    Ok(check
        .introduced
        .iter()
        .map(|violation| &violation.result)
        .filter(|result| result.severity == medulla_shacl::report::Severity::Violation)
        .map(|result| {
            let path = result.path.as_deref().map(|path| bare(path).to_string());
            Introduced {
                node: bare(&result.focus_node).to_string(),
                reason: RejectReason::ShapeViolation {
                    shape: bare(&result.source_shape).to_string(),
                    path: path.clone().unwrap_or_default(),
                    message: result.message.clone().unwrap_or_default(),
                },
                path,
            }
        })
        .collect())
}

/// Reject every candidate that is left, with the first of `violations`; nothing when there is
/// none.
fn reject_remaining(
    violations: &[Introduced],
    candidates: &[Candidate],
    rejected: &mut BTreeMap<usize, RejectReason>,
) {
    let Some(violation) = violations.first() else {
        return;
    };
    for position in alive(candidates, rejected) {
        rejected.insert(candidates[position].index, violation.reason.clone());
    }
}

/// Reject the candidates that introduce a shape violation, in at most `rounds` rounds. Every
/// candidate left at the end passed a check together with the others that are left: a violation
/// that names no candidate, and one still there after the last round, rejects them all.
fn reject_shape_violations(
    policy: &IcvPolicy,
    rounds: u32,
    focus: &FocusRead,
    candidates: &[Candidate],
    rejected: &mut BTreeMap<usize, RejectReason>,
) -> Result<(), String> {
    for round in 1..=rounds {
        let surviving = alive(candidates, rejected);
        let violations = introduced_violations(policy, focus, candidates, &surviving)?;
        let mut rejected_now = false;
        for violation in &violations {
            let blamed = blamed_for(
                candidates,
                &surviving,
                &violation.node,
                violation.path.as_deref(),
            );
            let chosen: Vec<usize> = if round == rounds {
                blamed
            } else {
                loser(candidates, &blamed).into_iter().collect()
            };
            for position in chosen {
                rejected_now = true;
                rejected
                    .entry(candidates[position].index)
                    .or_insert_with(|| violation.reason.clone());
            }
        }
        if !rejected_now {
            reject_remaining(&violations, candidates, rejected);
            return Ok(());
        }
    }
    // The last round rejected candidates, and what is left was not checked without them.
    let surviving = alive(candidates, rejected);
    let violations = introduced_violations(policy, focus, candidates, &surviving)?;
    reject_remaining(&violations, candidates, rejected);
    Ok(())
}

/// SHACL validation and the bounded consistency check over the candidates, fact by fact
/// (MEDULLA-INGEST-WORKER-R921.3). Returns the rejection of each candidate that fails; a
/// candidate not in the map is admitted.
fn validate_candidates(
    ctx: &OntologyContext<'_>,
    candidates: &[Candidate],
) -> Result<BTreeMap<usize, RejectReason>, String> {
    let mut rejected: BTreeMap<usize, RejectReason> = BTreeMap::new();
    if candidates.is_empty() {
        return Ok(rejected);
    }
    let focus_ids: Vec<String> = candidates
        .iter()
        .flat_map(|candidate| candidate.triples.iter())
        .flat_map(|triple| {
            let object = match &triple.object {
                Term::NamedNode(object) => Some(object.as_str().to_string()),
                _ => None,
            };
            std::iter::once(iri_text(&triple.subject)).chain(object)
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let focus = (ctx.focus)(&focus_ids)?;

    // (1) Shapes: the check repeats without the rejected candidates.
    if let Some(policy) = ctx.policy {
        let rounds = ctx.max_rounds.max(1);
        reject_shape_violations(policy, rounds, &focus, candidates, &mut rejected)?;
    }

    // (2) Consistency over the tenant TBox, the base and the surviving candidates.
    let budget = DerivationBudget::new(ctx.reasoning_steps);
    // The tenant TBox and the base are the same in every check of the loop.
    let held: Vec<Triple> = ctx
        .ontology
        .iter()
        .cloned()
        .chain(focus.base.iter().map(|triple| triple.into_owned()))
        .collect();
    let witness_without = |surviving: &[usize], skipped: Option<usize>| {
        let mut triples = held.clone();
        for position in surviving
            .iter()
            .filter(|position| Some(**position) != skipped)
        {
            triples.extend(candidates[*position].triples.iter().cloned());
        }
        inconsistency_witness_within(&triples, budget)
    };
    loop {
        let surviving = alive(candidates, &rejected);
        if surviving.is_empty() {
            break;
        }
        match witness_without(&surviving, None) {
            Err(_) => {
                for position in surviving {
                    rejected.insert(
                        candidates[position].index,
                        RejectReason::ReasoningBudget {
                            steps: ctx.reasoning_steps,
                        },
                    );
                }
                break;
            }
            Ok(None) => break,
            Ok(Some(witness)) => {
                let individual = bare(&witness).to_string();
                let position =
                    restoring_candidate(candidates, &surviving, &individual, |skipped| {
                        witness_without(&surviving, Some(skipped))
                    });
                let Some(position) = position else { break };
                rejected.insert(
                    candidates[position].index,
                    RejectReason::Inconsistent {
                        witness: individual,
                    },
                );
            }
        }
    }
    Ok(rejected)
}

/// Admit `facts` against the ontology of `ctx`: the closed-vocabulary check, then the shape and
/// consistency validation (MEDULLA-INGEST-WORKER-R921.4). One verdict per fact, in batch order.
pub fn admit_against_ontology(
    ctx: &OntologyContext<'_>,
    facts: &[ExtractedFact],
) -> Result<AdmissionOutcome, String> {
    let mut verdicts: Vec<Option<CandidateVerdict>> = vec![None; facts.len()];
    let mut candidates = Vec::new();
    for (index, fact) in facts.iter().enumerate() {
        match closed_vocabulary(ctx, index, fact) {
            Ok(candidate) => candidates.push(candidate),
            Err(reason) => verdicts[index] = Some(CandidateVerdict::Rejected { reason }),
        }
    }
    let rejected = validate_candidates(ctx, &candidates)?;
    for candidate in &candidates {
        verdicts[candidate.index] = Some(match rejected.get(&candidate.index) {
            Some(reason) => CandidateVerdict::Rejected {
                reason: reason.clone(),
            },
            None => CandidateVerdict::Admitted {
                triples: candidate.triples.iter().map(wire).collect(),
            },
        });
    }
    Ok(AdmissionOutcome {
        verdicts: verdicts
            .into_iter()
            .map(|verdict| verdict.expect("every fact has a verdict"))
            .collect(),
    })
}

/// The subject of a triple as a bare IRI.
pub fn subject_iri(triple: &Triple) -> String {
    iri_text(&triple.subject)
}

/// The provenance an extraction carries into each admitted triple.
pub fn provenance_properties(
    provenance: &ExtractionProvenance,
) -> serde_json::Map<String, serde_json::Value> {
    let mut properties = serde_json::Map::new();
    properties.insert("extractor".into(), provenance.extractor.clone().into());
    properties.insert("model_id".into(), provenance.model_id.clone().into());
    properties.insert(
        "slice_digest".into(),
        provenance.slice_digest.clone().into(),
    );
    properties
}

#[cfg(test)]
mod entity_identity_tests {
    use super::{hashed_entity_iri, LabelResolver};

    // spec: MEDULLA-INGEST-WORKER-R921.4
    #[test]
    fn the_hashed_identity_is_per_tenant_and_class_and_stable() {
        let first = hashed_entity_iri("t1", "Man", "Bob").unwrap();
        assert_eq!(first, hashed_entity_iri("t1", "Man", "Bob").unwrap());
        assert_ne!(first, hashed_entity_iri("t2", "Man", "Bob").unwrap());
        assert_ne!(first, hashed_entity_iri("t1", "Woman", "Bob").unwrap());
        assert!(first.contains("entity-"));
    }

    // spec: MEDULLA-INGEST-WORKER-R921.4
    #[test]
    fn one_label_is_one_individual_whatever_class_a_mention_gives() {
        let resolver = LabelResolver::new("t1");
        let as_man = resolver.resolve("Man", "Bob").unwrap();
        assert_eq!(resolver.resolve("Woman", "Bob").unwrap(), as_man);
        assert_eq!(as_man, hashed_entity_iri("t1", "Man", "Bob").unwrap());
        assert_ne!(resolver.resolve("Man", "Carl").unwrap(), as_man);
    }
}

#[cfg(test)]
mod conflict_choice_tests {
    use super::{restoring_candidate, Candidate};
    use medulla_rdf::oxrdf::{NamedNode, Triple};

    fn candidate(index: usize, subject: &str, object: &str) -> Candidate {
        let iri = |name: &str| NamedNode::new(format!("urn:t:{name}")).unwrap();
        Candidate {
            index,
            confidence: 1.0,
            triples: vec![Triple::new(iri(subject), iri("p"), iri(object))],
        }
    }

    // spec: MEDULLA-INGEST-WORKER-R921.3
    #[test]
    fn the_candidate_whose_removal_restores_the_component_is_the_one_rejected() {
        // Candidate 0 names the witness `dora`; candidate 1 holds the clash. Removing 0 leaves
        // the component inconsistent on another individual that 0 names; removing 1 restores.
        let candidates = vec![candidate(0, "bob", "dora"), candidate(1, "bob", "fay")];
        let chosen = restoring_candidate(&candidates, &[0, 1], "urn:t:dora", |skipped| {
            Ok::<_, ()>(if skipped == 1 {
                None
            } else {
                Some("urn:t:bob".to_string())
            })
        });
        assert_eq!(chosen, Some(1), "the valid fact naming the witness is kept");
    }

    // spec: MEDULLA-INGEST-WORKER-R921.3
    #[test]
    fn with_no_single_restoring_removal_the_newest_naming_the_witness_goes() {
        let candidates = vec![candidate(0, "bob", "dora"), candidate(1, "bob", "dora")];
        let chosen = restoring_candidate(&candidates, &[0, 1], "urn:t:dora", |_| {
            Ok::<_, ()>(Some("urn:t:dora".to_string()))
        });
        assert_eq!(chosen, Some(1));
    }
}

#[cfg(test)]
mod unattributed_violation_tests {
    use super::*;

    const PREFIXES: &str = "@prefix ex: <urn:t:> . @prefix sh: <http://www.w3.org/ns/shacl#> . ";

    fn turtle(text: &str) -> Vec<Triple> {
        medulla_rdf::mapping::parse_turtle(&format!("{PREFIXES}{text}")).unwrap()
    }

    fn candidate(index: usize, text: &str) -> Candidate {
        Candidate {
            index,
            confidence: 1.0,
            triples: turtle(text),
        }
    }

    /// The index and path of each rejected candidate, when `ex:root` may reach one node over
    /// `ex:p/ex:q` and already reaches `ex:one`, a node has at most one `ex:r`, and a node with
    /// `ex:u` needs `ex:v`.
    fn rejected(candidates: &[Candidate], max_rounds: u32) -> Vec<(usize, String)> {
        let mut shapes = Graph::new();
        for triple in turtle(
            "ex:Reach a sh:NodeShape ; sh:targetNode ex:root ; \
             sh:property [ sh:path ( ex:p ex:q ) ; sh:maxCount 1 ] . \
             ex:One a sh:NodeShape ; sh:targetSubjectsOf ex:r ; \
             sh:property [ sh:path ex:r ; sh:maxCount 1 ] . \
             ex:Needs a sh:NodeShape ; sh:targetSubjectsOf ex:u ; \
             sh:property [ sh:path ex:v ; sh:minCount 1 ] .",
        ) {
            shapes.insert(&triple);
        }
        let policy = IcvPolicy::new(shapes);
        let focus = |_: &[String]| {
            let mut base = Graph::new();
            for triple in turtle("ex:root ex:p ex:middle . ex:middle ex:q ex:one .") {
                base.insert(&triple);
            }
            Ok(FocusRead {
                base,
                inferred: Vec::new(),
            })
        };
        let ctx = OntologyContext {
            tenant: "t",
            ontology: &[],
            vocabulary: &Vocabulary::default(),
            policy: Some(&policy),
            focus: &focus,
            resolve: &|_, _| None,
            max_rounds,
            reasoning_steps: 200_000,
        };
        validate_candidates(&ctx, candidates)
            .unwrap()
            .into_iter()
            .map(|(index, reason)| match reason {
                RejectReason::ShapeViolation { path, .. } => (index, path),
                other => panic!("a shape rejection: {other:?}"),
            })
            .collect()
    }

    // spec: MEDULLA-INGEST-WORKER-R921.3
    #[test]
    fn a_violation_no_candidate_names_refuses_the_batch() {
        // The violation is on `ex:root`, two hops from the only node the candidate names.
        let refused = rejected(&[candidate(0, "ex:middle ex:q ex:two .")], 4);
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(refused[0].1.contains("urn:t:q"), "{refused:?}");
        // A candidate that breaks no shape is admitted under the same policy.
        assert!(rejected(&[candidate(0, "ex:other ex:q ex:two .")], 4).is_empty());
    }

    // spec: MEDULLA-INGEST-WORKER-R921.3
    #[test]
    fn an_attributed_rejection_does_not_hide_an_unattributed_violation() {
        let batch = [
            candidate(0, "ex:middle ex:q ex:two ."),
            candidate(1, "ex:s ex:r ex:a ."),
            candidate(2, "ex:s ex:r ex:b ."),
        ];
        for max_rounds in [1, 4] {
            let refused: Vec<usize> = rejected(&batch, max_rounds)
                .into_iter()
                .map(|(index, _)| index)
                .collect();
            assert_eq!(refused, [0, 1, 2], "{max_rounds} rounds");
        }
    }

    // spec: MEDULLA-INGEST-WORKER-R921.3
    #[test]
    fn a_violation_the_last_round_leaves_behind_refuses_the_rest() {
        // Candidates 1 and 2 clash on `ex:r`; candidate 0 needs the `ex:v` candidate 1 adds.
        let batch = [
            candidate(0, "ex:s ex:u ex:x ."),
            candidate(1, "ex:s ex:v ex:y ; ex:r ex:a ."),
            candidate(2, "ex:s ex:r ex:b ."),
        ];
        // One round rejects both clashing candidates, which leaves candidate 0 in violation.
        let last = rejected(&batch, 1);
        let paths: Vec<(usize, &str)> = last
            .iter()
            .map(|(index, path)| (*index, path.as_str()))
            .collect();
        assert_eq!(paths, [(0, "urn:t:v"), (1, "urn:t:r"), (2, "urn:t:r")]);
        // With rounds to spare only the later clashing candidate goes.
        assert_eq!(rejected(&batch, 4), [(2, "urn:t:r".to_string())]);
    }
}
