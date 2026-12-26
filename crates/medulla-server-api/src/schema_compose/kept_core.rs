//! The shipped core, composed once per process (MEDULLA-TYPED-PACKS-R051.3).
//!
//! Every schema a graph attaches is composed with the same core catalog, which is far larger
//! than any attached document. This module keeps what the core alone decides: its triples in
//! order, its declarations, its compiled shapes and its reasoning
//! ([`medulla_reasoner::tableau::KeptCore`]). A composition then reads the attached documents
//! only.
//!
//! The kept core only accepts, and it accepts exactly what the whole composition accepts, with
//! the same triples in the same order, the same shapes and the same budget steps. Everything
//! else (a refused document, a structure that spans core and document)
//! returns `None` here, and [`super::compose_whole`] decides it.
//!
//! One core is held for the process, not one per graph or tenant. It is identified by the
//! digest of its sources; another digest replaces it together with its decision cache. Nothing
//! an attached source brings is written to it, apart from decisions keyed by the digest of the
//! axioms and assertions decided, in a cache of fixed size: no source, connector or tenant is
//! named there.

use super::*;
use medulla_method_contract::contract::Digest256;
use medulla_reasoner::owl::DerivationBudget;
use medulla_reasoner::tableau::KeptCore as KeptReasoning;

/// The most triples of its own a composition holds that counts as a small one.
const SMALL_TRIPLES: usize = 1_000;

struct Core {
    /// In the order of the composition.
    ontology: Vec<(String, Triple)>,
    held: Held,
    declarations: BTreeMap<String, BTreeSet<String>>,
    policy: Arc<medulla_shacl::CompiledPolicy>,
    wide: WideShapes,
    reasoning: KeptReasoning,
}

/// What the attached sources of one composition add to the core.
pub(super) struct Entering {
    core: Arc<Core>,
    added: Vec<(String, Triple)>,
}

impl std::fmt::Debug for Entering {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entering")
            .field("added", &self.added.len())
            .finish_non_exhaustive()
    }
}

impl Entering {
    /// The triples of the core and of the attached sources, in the order of their renderings.
    pub(super) fn triples(&self) -> impl Iterator<Item = &Triple> {
        let mut core = self.core.ontology.iter().peekable();
        let mut added = self.added.iter().peekable();
        let merged = std::iter::from_fn(move || match (core.peek(), added.peek()) {
            (Some((held, _)), Some((other, _))) if other < held => added.next(),
            (None, _) => added.next(),
            _ => core.next(),
        });
        merged.map(|(_, triple)| triple)
    }

    /// Whether the entry holds little of its own: the triples of its documents, and neither a
    /// copy of the core's nor shapes compiled for it.
    pub(super) fn is_small(&self, policy: &Arc<medulla_shacl::CompiledPolicy>) -> bool {
        self.added.len() <= SMALL_TRIPLES && Arc::ptr_eq(policy, &self.core.policy)
    }

    /// The steps the full-ABox check of the composition spends to accept it, or `None` when it
    /// is not accepted within `budget`.
    pub(super) fn accepted_steps(&self, budget: DerivationBudget) -> Option<u64> {
        let extension = self.core.reasoning.extend(&self.added)?;
        extension.accepted_individuals(budget)
    }
}

/// The composition of `sources` on the kept core, or `None` when it has to be composed whole.
pub(super) fn compose(sources: &GraphSchemaSources) -> Option<ComposedSchema> {
    if sources.dynamic.is_empty() || sources.dynamic.values().any(must_be_composed_whole) {
        return None;
    }
    // Held while a core is built, so callers that arrive together build it once.
    static KEPT: parking_lot::Mutex<Kept> = parking_lot::Mutex::new(None);
    let core = current(&mut KEPT.lock(), sources)?;
    let documents = sources.dynamic.iter().filter_map(|(id, source)| {
        let document = source.ontology_ttl.as_deref()?;
        Some((id.as_str(), document))
    });
    let added = compose_beside(&core.held, documents, false).ok()?;
    if added.iter().any(|part| core.is_redefined_by(&part.triple)) {
        return None;
    }
    let triples: Vec<Triple> = added.iter().map(|part| part.triple.clone()).collect();
    medulla_reasoner::owl::validate_supported_profile(&triples).ok()?;
    let added: Vec<(String, Triple)> = added
        .into_iter()
        .map(|part| (part.key, part.triple))
        .collect();
    if !core.reasoning.extend(&added)?.is_coherent() {
        return None;
    }
    let policy = core.policy_with(sources)?;
    Some(ComposedSchema {
        policy,
        ontology: OnceLock::new(),
        abox_consistent: parking_lot::Mutex::new(false),
        entering: Some(Entering { core, added }),
    })
}

/// A forged core origin is refused by name.
fn must_be_composed_whole(source: &GraphSchemaSource) -> bool {
    matches!(source.origin, SchemaSourceOrigin::Core { .. })
}

/// The core this process keeps, under the digest of its sources.
type Kept = Option<(Digest256, Arc<Core>)>;

/// The kept core of these sources' core catalog, built when `kept` holds another one or none.
fn current(kept: &mut Kept, sources: &GraphSchemaSources) -> Option<Arc<Core>> {
    let alone = GraphSchemaSources {
        core: sources.core.clone(),
        dynamic: BTreeMap::new(),
        approvals: Default::default(),
    };
    let digest = alone.composed_digest();
    if let Some((_, core)) = kept.as_ref().filter(|(of, _)| *of == digest) {
        return Some(Arc::clone(core));
    }
    let core = Arc::new(Core::build(&alone)?);
    *kept = Some((digest, Arc::clone(&core)));
    Some(core)
}

impl Core {
    /// The compiled shapes of the core and of the attached sources, or `None` when they do not
    /// compose. No shape is read by the reasoner and no axiom by a shape, so the ontology is
    /// composed on the kept core whatever shapes come with it.
    fn policy_with(
        &self,
        sources: &GraphSchemaSources,
    ) -> Option<Arc<medulla_shacl::CompiledPolicy>> {
        let mut attached = sources.dynamic.values();
        if attached.all(|source| source.shapes_ttl.is_none()) {
            note_wide_shapes(sources, &self.wide);
            return Some(Arc::clone(&self.policy));
        }
        let shapes = compose_documents(sources.shapes(), true).ok()?;
        validate_named_shape_ownership(shapes.iter()).ok()?;
        let mut graph = Graph::new();
        for part in &shapes {
            graph.insert(&part.triple);
        }
        let policy = medulla_shacl::CompiledPolicy::compile(graph);
        note_wide_shapes(sources, &wide_shapes(&policy));
        Some(Arc::new(policy))
    }

    fn build(sources: &GraphSchemaSources) -> Option<Self> {
        // This binary's core is composed once, and its compiled shapes are shared with it.
        let composed = match sources.validate() {
            Ok(()) => compose_checked(sources).ok()?,
            // Not this binary's catalog, so not the composition that is shared for it.
            Err(_) => Arc::new(compose_whole(sources).ok()?),
        };
        let ontology: Vec<(String, Triple)> = composed
            .ontology()
            .iter()
            .map(|triple| (triple.to_string(), triple.clone()))
            .collect();
        let documents = sources
            .ontologies()
            .map(|(_, document)| Digest256::sha256(document.as_bytes()).to_hex())
            .collect();
        let mut declarations = BTreeMap::<String, BTreeSet<String>>::new();
        for (key, triple) in &ontology {
            if is_named_declaration(triple) {
                let subject = declarations.entry(triple.subject.to_string()).or_default();
                subject.insert(key.clone());
            }
        }
        Some(Self {
            held: Held {
                documents,
                triples: ontology.iter().map(|(key, _)| key.clone()).collect(),
            },
            declarations,
            policy: Arc::clone(composed.policy()),
            wide: wide_shapes(composed.policy()),
            reasoning: KeptReasoning::build(&ontology)?,
            ontology,
        })
    }

    /// Does `triple`, which the core does not hold, declare a term of the core?
    fn is_redefined_by(&self, triple: &Triple) -> bool {
        is_named_declaration(triple) && self.declarations.contains_key(&triple.subject.to_string())
    }
}

#[cfg(test)]
#[path = "kept_core_tests.rs"]
mod tests;
