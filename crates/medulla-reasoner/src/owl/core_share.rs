//! The shipped core ontology, analysed once per reasoner (MEDULLA-FEDERATED-QUERY-R010.2).
//!
//! Every reasoning call merges the whole shipped core ontology with the graph's own
//! axioms, and the core is the same in every call of a build. This module keeps what is
//! computed from the core alone, keyed by the digest of its documents: its sorted triples,
//! the roles it declares, whether it needs the tableau, and the EL/RL saturation of the
//! core with confidences. A call then adds only what the graph itself brings.
//!
//! OWL entailment is monotone, and so is the EL/RL completion: adding axioms to a saturated
//! core only adds consequences ([`Reasoner::add_axioms`]), so the saturation of the core
//! plus the graph equals the saturation of their union. The cache holds the shipped core
//! only, never a tenant's axioms: a graph's own ontology documents are the dynamic schema
//! sources and are read per call. Entries are immutable and shared by [`Arc`]; the cache is
//! bounded.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use medulla_graph_core::graph::GraphView;
use medulla_graph_schema_sources::GraphSchemaSource;
use oxrdf::Triple;

use super::{
    ontology_document_triples, ontology_role_iris, parse_ontology, project_native_labels,
    push_edge_triples, push_node_type_triples, Classification, Reasoner,
};

/// How many distinct cores one reasoner keeps before it drops the oldest.
const CORE_LIMIT: usize = 4;

/// One ontology document of a view: its source id, its text and the digest of its text.
type Document<'a> = (&'a str, &'a str, String);

/// What is computed from the shipped core alone.
pub(super) struct CoreOntology {
    /// The digest of the core's documents and source ids.
    key: String,
    /// The core's triples, sorted by their rendering and deduplicated.
    triples: Vec<Triple>,
    /// The rendering each of `triples` is sorted by.
    keys: Vec<String>,
    /// The role IRIs the core declares, for the projection of native edge labels.
    roles: BTreeSet<String>,
    /// Whether the core alone uses a construct outside the EL/RL envelope.
    #[cfg(feature = "owl-dl")]
    needs_tableau: bool,
    /// The weighted EL/RL saturation of the core alone.
    el: Reasoner,
}

/// The cores one reasoner has analysed.
#[derive(Default)]
pub(super) struct CoreCache {
    entries: Mutex<Vec<(String, Arc<CoreOntology>)>>,
}

/// The documents of one view, split into the shipped core and the graph's own.
struct ViewOntology<'a> {
    key: String,
    core: Vec<Document<'a>>,
    dynamic: Vec<Document<'a>>,
}

/// What one call has to classify: the shared core, the graph's own triples (sorted by their
/// rendering, deduplicated) and the explicit ontology the caller passed in.
pub(super) struct SplitInput {
    core: Arc<CoreOntology>,
    user: Vec<Triple>,
    user_keys: Vec<String>,
    extra: Vec<Triple>,
}

/// The results a call computes from a [`SplitInput`] before the hybrid pass.
pub(super) struct Precomputed {
    pub(super) classification: Classification,
    #[cfg(feature = "owl-dl")]
    pub(super) needs_tableau: bool,
}

fn digest_hex(text: &str) -> String {
    medulla_method_contract::contract::Digest256::sha256(text.as_bytes()).to_hex()
}

/// The documents of `sources` in order, each digest once across `seen`.
fn documents<'a>(
    sources: &'a BTreeMap<String, GraphSchemaSource>,
    seen: &mut BTreeSet<String>,
) -> Vec<Document<'a>> {
    let mut out = Vec::new();
    for (id, source) in sources {
        let Some(document) = source.ontology_ttl.as_deref() else {
            continue;
        };
        let digest = digest_hex(document);
        if seen.insert(digest.clone()) {
            out.push((id.as_str(), document, digest));
        }
    }
    out
}

fn view_ontology(view: &GraphView) -> ViewOntology<'_> {
    let mut seen = BTreeSet::new();
    let core = documents(&view.schema_sources.core, &mut seen);
    let dynamic = documents(&view.schema_sources.dynamic, &mut seen);
    let mut text = String::new();
    for (id, _, digest) in &core {
        text.push_str(id);
        text.push('=');
        text.push_str(digest);
        text.push('\n');
    }
    ViewOntology {
        key: digest_hex(&text),
        core,
        dynamic,
    }
}

/// `triples` sorted by their rendering and deduplicated, with the rendering of each.
fn sorted_unique(triples: Vec<Triple>) -> (Vec<Triple>, Vec<String>) {
    let mut keyed: Vec<(String, Triple)> = triples
        .into_iter()
        .map(|triple| (triple.to_string(), triple))
        .collect();
    keyed.sort_by(|left, right| left.0.cmp(&right.0));
    keyed.dedup_by(|later, earlier| later.0 == earlier.0);
    keyed.into_iter().map(|(key, triple)| (triple, key)).unzip()
}

fn scoped_triples(documents: &[Document<'_>]) -> Vec<Triple> {
    documents
        .iter()
        .flat_map(|(id, document, digest)| ontology_document_triples(id, document, digest))
        .collect()
}

impl CoreOntology {
    fn build(ont: &ViewOntology<'_>) -> Self {
        let (triples, keys) = sorted_unique(scoped_triples(&ont.core));
        let roles = ontology_role_iris(&triples);
        let mut el = Reasoner::from_triples(&triples);
        let _ = el.classify_weighted();
        Self {
            key: ont.key.clone(),
            #[cfg(feature = "owl-dl")]
            needs_tableau: crate::tableau::needs_tableau(&triples),
            triples,
            keys,
            roles,
            el,
        }
    }
}

impl CoreCache {
    /// The analysed core of `ont`, built once and shared by later calls.
    fn core_of(&self, ont: &ViewOntology<'_>) -> Arc<CoreOntology> {
        if let Ok(entries) = self.entries.lock() {
            if let Some((_, hit)) = entries.iter().find(|(key, _)| *key == ont.key) {
                return Arc::clone(hit);
            }
        }
        // Build outside the lock so a long build never blocks another caller's lookup.
        let built = Arc::new(CoreOntology::build(ont));
        // A poisoned lock leaves the cache alone: it only saves a build.
        if let Ok(mut entries) = self.entries.lock() {
            if let Some((_, hit)) = entries.iter().find(|(key, _)| *key == ont.key) {
                return Arc::clone(hit);
            }
            if entries.len() >= CORE_LIMIT {
                entries.remove(0);
            }
            entries.push((ont.key.clone(), Arc::clone(&built)));
        }
        built
    }
}

/// Split the views of one call into the shared core and the graph's own triples. `None`
/// when the views do not share one core (or there is no view): the caller then takes the
/// unsplit path.
pub(super) fn split_views(
    cache: &CoreCache,
    views: &[&GraphView],
    extra_ontology_triples: &[Triple],
) -> Option<SplitInput> {
    let mut shared: Option<Arc<CoreOntology>> = None;
    let mut user = Vec::new();
    for view in views {
        let ont = view_ontology(view);
        let core = cache.core_of(&ont);
        match &shared {
            Some(first) if first.key != core.key => return None,
            Some(_) => {}
            None => shared = Some(Arc::clone(&core)),
        }
        let dynamic = scoped_triples(&ont.dynamic);
        let mut roles = core.roles.clone();
        roles.extend(ontology_role_iris(&dynamic));
        let labels = project_native_labels(&roles);
        user.extend(dynamic);
        push_edge_triples(view, &labels, &mut user);
        push_node_type_triples(view, &mut user);
    }
    let (user, user_keys) = sorted_unique(user);
    shared.map(|core| SplitInput {
        core,
        user,
        user_keys,
        extra: extra_ontology_triples.to_vec(),
    })
}

impl SplitInput {
    /// The union of the core and the graph's own triples as one list in the order the
    /// unsplit gather gives it: the sorted, deduplicated union of the core and the graph,
    /// then the explicit ontology as passed.
    pub(super) fn triples(&self) -> Vec<Triple> {
        let core = &self.core;
        let mut out = Vec::with_capacity(core.triples.len() + self.user.len() + self.extra.len());
        let (mut left, mut right) = (0, 0);
        while left < core.triples.len() && right < self.user.len() {
            match core.keys[left].cmp(&self.user_keys[right]) {
                std::cmp::Ordering::Less => {
                    out.push(core.triples[left].clone());
                    left += 1;
                }
                std::cmp::Ordering::Greater => {
                    out.push(self.user[right].clone());
                    right += 1;
                }
                std::cmp::Ordering::Equal => {
                    out.push(core.triples[left].clone());
                    left += 1;
                    right += 1;
                }
            }
        }
        out.extend_from_slice(&core.triples[left..]);
        out.extend_from_slice(&self.user[right..]);
        out.extend_from_slice(&self.extra);
        out
    }

    /// The EL/RL classification of the union, continued from the saturated core, and
    /// whether the union needs the tableau.
    pub(super) fn precomputed(&self) -> Precomputed {
        let own: Vec<Triple> = self.user.iter().chain(&self.extra).cloned().collect();
        let mut el = self.core.el.clone();
        let classification = el.add_axioms(parse_ontology(&own));
        Precomputed {
            classification,
            #[cfg(feature = "owl-dl")]
            needs_tableau: self.core.needs_tableau || crate::tableau::needs_tableau(&own),
        }
    }
}
