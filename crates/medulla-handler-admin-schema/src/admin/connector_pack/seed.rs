//! Bounded connect-time seed graph preparation (MEDULLA-TYPED-PACKS-R104.2).
//!
//! This module owns the pure validation and per-part replacement plan.  The
//! ConnectorPack import (`import/seed_entries.rs`) and the projection writer
//! (`reproject/surface.rs`) are its callers (R104.3); keeping this step
//! independent means a rejected seed never reaches either commit authority.

use std::collections::{BTreeMap, BTreeSet};

use medulla_catalog_types::{
    connector_pack::SeedGraphImport, connector_pack::SeedPart, connector_pack::SeedPartKey,
};
use medulla_graph_schema_sources::GraphSchemaSources;
use medulla_method_contract::contract::Digest256;
use medulla_persistence_catalog_ledgers::connector_pack::surface_stamp::authored_stamp_violation;
use medulla_rdf::oxrdf::{BlankNode, Graph, NamedOrBlankNode, Term, Triple};

use medulla_handler_admin_pack_validation::admin::connector_pack::surface_vocab::foreign_link;
use medulla_handler_admin_pack_validation::retired_terms::first_retired;

/// Maximum number of triples emitted by one seed part parser.
pub const MAX_SEED_TRIPLES: usize = 50_000;
/// Maximum UTF-8 byte size of all seed parts in one import.
pub const MAX_SEED_BYTES: usize = 8 * 1024 * 1024;

/// The SHACL predicate by which a shape names one node as its target.
const SH_TARGET_NODE: &str = "http://www.w3.org/ns/shacl#targetNode";

/// The canonical representation held by the later persistence/projection step.
/// It deliberately keeps only the canonical N-Quads and digest; no caller-owned
/// Turtle bytes can become a second graph representation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedPartState {
    pub digest: Digest256,
    pub canonical_nquads: String,
    pub triple_count: usize,
}

/// The current seed content (digest and parts) used to make a partial replacement
/// plan. A snapshot of data, not a lifecycle, so it carries no state machine
/// (MEDULLA-TYPED-PACKS-R810.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedGraphContent {
    pub content_digest: Digest256,
    pub parts: BTreeMap<SeedPartKey, SeedPartState>,
}

/// What the one eventual commit must do with the seed parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeedImportOutcome {
    /// The caller supplied the already-visible content digest.
    Unchanged,
    /// No prior seed state exists; all supplied parts are new.
    Inserted,
    /// Only the listed parts differ from the current state.
    Replaced {
        changed_parts: BTreeSet<SeedPartKey>,
    },
}

/// A validated, atomic replacement plan.  R104.3 supplies the durable commit
/// around this plan; this module never mutates graph state itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedImportPlan {
    pub outcome: SeedImportOutcome,
    pub content: SeedGraphContent,
}

/// Parse, validate and prepare one seed graph against the composed SHACL graph.
///
/// The parser and validator run before the returned state is exposed to a
/// caller.  A changed import copies unchanged parts from `current`, so a
/// later commit can replace one part without rewriting the other two.  The
/// content digest is compared after parsing so a reused digest cannot bypass
/// Turtle or SHACL validation.
pub fn prepare_seed_import(
    seed: &SeedGraphImport,
    current: Option<&SeedGraphContent>,
    shapes: &Graph,
    sources: &GraphSchemaSources,
) -> Result<SeedImportPlan, String> {
    let total_bytes = seed.parts.values().try_fold(0usize, |total, part| {
        total
            .checked_add(part.turtle.len())
            .ok_or_else(|| "SEED_TOO_LARGE: seed byte size overflow".to_string())
    })?;
    if total_bytes > MAX_SEED_BYTES {
        return Err(format!(
            "SEED_TOO_LARGE: seed graph exceeds {MAX_SEED_BYTES} bytes"
        ));
    }

    let domain_predicates = domain_predicates(sources)?;
    let mut parts = current.map(|state| state.parts.clone()).unwrap_or_default();
    let mut changed_parts = BTreeSet::new();
    let mut total_triples = 0usize;
    for (key, part) in &seed.parts {
        if part.key != *key {
            return Err(format!(
                "SEED_INVALID: map key {:?} does not match part key {:?}",
                key, part.key
            ));
        }
        let validated =
            validate_seed_part(seed.connector.as_str(), part, shapes, &domain_predicates)?;
        total_triples = total_triples
            .checked_add(validated.triple_count)
            .ok_or_else(|| "SEED_TOO_LARGE: seed triple count overflow".to_string())?;
        if total_triples > MAX_SEED_TRIPLES {
            return Err(format!(
                "SEED_TOO_LARGE: seed graph exceeds {MAX_SEED_TRIPLES} triples"
            ));
        }
        if parts.get(key) != Some(&validated) {
            changed_parts.insert(*key);
            parts.insert(*key, validated);
        }
    }

    let outcome = match current {
        None => SeedImportOutcome::Inserted,
        Some(current_content)
            if changed_parts.is_empty()
                && current_content.content_digest == seed.content_digest =>
        {
            return Ok(SeedImportPlan {
                outcome: SeedImportOutcome::Unchanged,
                content: current_content.clone(),
            });
        }
        Some(current_content) if changed_parts.is_empty() => {
            return Err(format!(
                "SEED_DIGEST_MISMATCH: content digest {} has no changed part relative to {}",
                seed.content_digest, current_content.content_digest
            ));
        }
        Some(current_content) if current_content.content_digest == seed.content_digest => {
            return Err(format!(
                "SEED_DIGEST_MISMATCH: content digest {} has changed parts",
                seed.content_digest
            ));
        }
        Some(_) => SeedImportOutcome::Replaced { changed_parts },
    };
    Ok(SeedImportPlan {
        outcome,
        content: SeedGraphContent {
            content_digest: seed.content_digest,
            parts,
        },
    })
}

/// The seed content digest: SHA-256 over each part key and part digest, in
/// [`SeedPartKey`] order (MEDULLA-TYPED-PACKS-R104.3). A part the seed lacks is skipped.
pub fn seed_content_digest(parts: &BTreeMap<SeedPartKey, Digest256>) -> Digest256 {
    let mut folded = String::new();
    for (key, digest) in parts {
        folded.push_str(key.token());
        folded.push(':');
        folded.push_str(&digest.to_hex());
        folded.push('\n');
    }
    Digest256::sha256(folded.as_bytes())
}

/// The current seed content from the Turtle of the prior head's seed members: each
/// body is canonicalized again, so no stored digest is trusted
/// (MEDULLA-TYPED-PACKS-R104.3).
pub fn current_seed_content(
    turtle: &BTreeMap<SeedPartKey, String>,
) -> Result<SeedGraphContent, String> {
    let mut parts = BTreeMap::new();
    for (key, body) in turtle {
        let triples = medulla_rdf::mapping::parse_turtle_bounded(body, MAX_SEED_TRIPLES)
            .map_err(|error| format!("SEED_TURTLE_INVALID: {error}"))?;
        let canonical_nquads = canonical_nquads(&triples)?;
        parts.insert(
            *key,
            SeedPartState {
                digest: Digest256::sha256(canonical_nquads.as_bytes()),
                canonical_nquads,
                triple_count: triples.len(),
            },
        );
    }
    let digests = parts
        .iter()
        .map(|(key, part)| (*key, part.digest))
        .collect();
    Ok(SeedGraphContent {
        content_digest: seed_content_digest(&digests),
        parts,
    })
}

/// Compute the digest expected in [`SeedPart::digest`] from a Turtle body.
/// This is exposed to the focused handler test and keeps the exact digest rule
/// in one production function used by validation.
pub fn canonical_digest(turtle: &str) -> Result<Digest256, String> {
    let triples = medulla_rdf::mapping::parse_turtle_bounded(turtle, MAX_SEED_TRIPLES)
        .map_err(|error| format!("SEED_TURTLE_INVALID: {error}"))?;
    let canonical = canonical_nquads(&triples)?;
    Ok(Digest256::sha256(canonical.as_bytes()))
}

fn validate_seed_part(
    connector: &str,
    part: &SeedPart,
    shapes: &Graph,
    domain_predicates: &BTreeSet<String>,
) -> Result<SeedPartState, String> {
    let triples = medulla_rdf::mapping::parse_turtle_bounded(&part.turtle, MAX_SEED_TRIPLES)
        .map_err(|error| format!("SEED_TURTLE_INVALID: {error}"))?;
    if let Some(triple) = triples
        .iter()
        .find(|triple| domain_predicates.contains(triple.predicate.as_str()))
    {
        return Err(format!(
            "SEED_BULK_DATA: {:?} uses domain predicate {} on {}",
            part.key, triple.predicate, triple.subject
        ));
    }
    if let Some(refusal) = triples
        .iter()
        .find_map(|triple| surface_refusal(connector, triple))
    {
        return Err(refusal);
    }
    let mut data = Graph::new();
    for triple in &triples {
        data.insert(triple);
    }
    let report = medulla_shacl::validate(shapes, &data)
        .map_err(|error| format!("SEED_SHACL_VIOLATION: {error}"))?;
    // A shape can name a node of the pack's ontology (`sh:targetNode`). A part that does not
    // describe that node, or only refers to it, can neither satisfy nor break the shape.
    let described: BTreeSet<String> = triples
        .iter()
        .map(|triple| triple.subject.to_string())
        .collect();
    let named: BTreeSet<String> = shapes
        .iter()
        .filter(|triple| triple.predicate.as_str() == SH_TARGET_NODE)
        .map(|triple| triple.object.to_string())
        .collect();
    if let Some(result) = report.results.iter().find(|result| {
        described.contains(&result.focus_node) || !named.contains(&result.focus_node)
    }) {
        return Err(format!(
            "SEED_SHACL_VIOLATION: focus {}: {}",
            result.focus_node,
            result
                .message
                .as_deref()
                .unwrap_or("shape constraint failed")
        ));
    }
    let canonical_nquads = canonical_nquads(&triples)?;
    let digest = Digest256::sha256(canonical_nquads.as_bytes());
    if digest != part.digest {
        return Err(format!(
            "SEED_DIGEST_MISMATCH: {:?} declares {}, computed {}",
            part.key, part.digest, digest
        ));
    }
    Ok(SeedPartState {
        digest,
        canonical_nquads,
        triple_count: triples.len(),
    })
}

/// Why a seed triple may not state what it states about a surface node, or `None`. A seed
/// follows the rule of the pack ontology (MEDULLA-TYPED-PACKS-R102.5): the engine sets its own
/// properties, and a surface link names no other connector. A name of an earlier namespace is
/// refused.
fn surface_refusal(connector: &str, triple: &Triple) -> Option<String> {
    // Its digest covers the names of a seed part, so none of them can be read as another one.
    if let Some((old, current)) = first_retired(&triple.to_string()) {
        let instead = current.map_or_else(String::new, |iri| format!("; it is {iri} now"));
        return Some(format!("SEED_INVALID: {old} is a retired address{instead}"));
    }
    if authored_stamp_violation(std::slice::from_ref(triple)).is_some() {
        return Some(format!(
            "SEED_BULK_DATA: {} is set by the engine (subject {})",
            triple.predicate, triple.subject
        ));
    }
    foreign_link(connector, triple)
        .map(|iri| format!("SEED_INVALID: surface claim about another connector: {iri}"))
}

/// Every predicate declared by a schema source whose role is not `identity`,
/// `catalog` or `reference` (R104.4). The importer assigns `domain` to the
/// importing pack's own source, so those predicates are the pack's bulk-data
/// vocabulary and no seed triple may use them.
fn domain_predicates(sources: &GraphSchemaSources) -> Result<BTreeSet<String>, String> {
    const PROPERTY_TYPES: [&str; 4] = [
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#Property",
        "http://www.w3.org/2002/07/owl#ObjectProperty",
        "http://www.w3.org/2002/07/owl#DatatypeProperty",
        "http://www.w3.org/2002/07/owl#AnnotationProperty",
    ];
    const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
    let mut predicates = BTreeSet::new();
    for (id, source) in sources.all() {
        if source.role.allows_seed_predicates() {
            continue;
        }
        let Some(ontology) = source.ontology_ttl.as_deref() else {
            continue;
        };
        let triples = medulla_rdf::mapping::parse_turtle_bounded(ontology, MAX_SEED_TRIPLES)
            .map_err(|error| format!("SEED_INVALID: schema source {id} ontology: {error}"))?;
        for triple in &triples {
            if triple.predicate.as_str() != RDF_TYPE {
                continue;
            }
            if let (NamedOrBlankNode::NamedNode(subject), Term::NamedNode(object)) =
                (&triple.subject, &triple.object)
            {
                if PROPERTY_TYPES.contains(&object.as_str()) {
                    predicates.insert(subject.as_str().to_string());
                }
            }
        }
    }
    Ok(predicates)
}

/// Serialize a triple set as sorted, duplicate-free N-Quads with stable local
/// blank-node labels.  The sorted lines make source statement order irrelevant;
/// labels are normalized per document before serialization.
fn canonical_nquads(triples: &[Triple]) -> Result<String, String> {
    let labels = blank_node_labels(triples);
    let mut lines = BTreeSet::new();
    for triple in triples {
        let triple = remap_triple(triple, &labels);
        lines.insert(medulla_rdf::mapping::to_nquads(&[triple], None)?);
    }
    Ok(lines.into_iter().collect::<Vec<_>>().concat())
}

fn blank_node_labels(triples: &[Triple]) -> BTreeMap<String, String> {
    let mut source_labels = BTreeSet::new();
    for triple in triples {
        if let NamedOrBlankNode::BlankNode(node) = &triple.subject {
            source_labels.insert(node.as_str().to_string());
        }
        collect_term_labels(&triple.object, &mut source_labels);
    }
    source_labels
        .into_iter()
        .enumerate()
        .map(|(index, label)| (label, format!("b{index}")))
        .collect()
}

fn collect_term_labels(term: &Term, labels: &mut BTreeSet<String>) {
    match term {
        Term::BlankNode(node) => {
            labels.insert(node.as_str().to_string());
        }
        #[cfg(feature = "sparql-star")]
        Term::Triple(triple) => {
            if let NamedOrBlankNode::BlankNode(node) = &triple.subject {
                labels.insert(node.as_str().to_string());
            }
            collect_term_labels(&triple.object, labels);
        }
        _ => {}
    }
}

fn remap_triple(triple: &Triple, labels: &BTreeMap<String, String>) -> Triple {
    Triple::new(
        remap_subject(&triple.subject, labels),
        triple.predicate.clone(),
        remap_term(&triple.object, labels),
    )
}

fn remap_subject(
    subject: &NamedOrBlankNode,
    labels: &BTreeMap<String, String>,
) -> NamedOrBlankNode {
    match subject {
        NamedOrBlankNode::NamedNode(node) => NamedOrBlankNode::NamedNode(node.clone()),
        NamedOrBlankNode::BlankNode(node) => NamedOrBlankNode::BlankNode(BlankNode::new_unchecked(
            labels
                .get(node.as_str())
                .cloned()
                .unwrap_or_else(|| node.as_str().to_string()),
        )),
        #[allow(unreachable_patterns)]
        _ => subject.clone(),
    }
}

fn remap_term(term: &Term, labels: &BTreeMap<String, String>) -> Term {
    match term {
        Term::NamedNode(node) => Term::NamedNode(node.clone()),
        Term::BlankNode(node) => Term::BlankNode(BlankNode::new_unchecked(
            labels
                .get(node.as_str())
                .cloned()
                .unwrap_or_else(|| node.as_str().to_string()),
        )),
        Term::Literal(literal) => Term::Literal(literal.clone()),
        #[cfg(feature = "sparql-star")]
        Term::Triple(triple) => Term::Triple(Box::new(remap_triple(triple, labels))),
        #[allow(unreachable_patterns)]
        _ => term.clone(),
    }
}
