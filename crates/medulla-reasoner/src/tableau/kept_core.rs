//! An immutable core ontology that later documents are checked against.
//!
//! Every pack of a deployment is reasoned over together with the same shipped core, and the
//! core is far larger than any pack. A [`KeptCore`] holds what the core alone decides: its
//! finished EL⁺/RL closure, its axioms and assertions in order, and the verdict of each
//! independent group of its individuals with the steps the decision costs. An
//! [`CoreExtension`] is the core together with some more triples, and only what these
//! triples can change is decided again.
//!
//! **The answer is that of the whole.** An extension accepts exactly when the reasoner over
//! all triples together accepts:
//!
//! * An axiom is read from its triple and from the class expressions its subject and object
//!   root. Blank nodes belong to one document, so an axiom can span the core and the added
//!   triples only through a named expression node; [`KeptCore::extend`] then declines.
//! * EL⁺ completion is monotone: the closure of the union is the finished closure continued
//!   ([`crate::owl::Reasoner::add_axioms`]).
//! * A group of individuals keeps its verdict when no added assertion or nominal names one
//!   of its individuals and every added axiom is ⊥-local to its signature: its locality
//!   module is then the same set of axioms in the same order ([`super::module`]). Its steps
//!   are charged as if it had been searched, so a budget ends where it would have ended.
//!
//! It only accepts. Whatever it does not accept (a refusal, a spent budget, a structure
//! across the border) the caller decides over the whole, which names the reason.
//!
//! The core is not changed by an extension, and the only thing an extension leaves behind
//! is a decision keyed by the digest of what was decided, in a cache of fixed size.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use oxrdf::{NamedOrBlankNode, Term, Triple};

use super::abox::{GroupVerdict, Prepared, SearchBudget};
use super::decision_cache::DecisionCache;
use super::engine::ReasonerConfig;
use super::module::ModuleIndex;
use super::{apply_dl_triple, needs_tableau, DlOntology};
use crate::owl::{self, DerivationBudget, TripleIndex};

/// The predicates that describe the inside of a class expression, a list or an axiom node.
const EXPRESSION_PREDICATES: &[&str] = &[
    super::OWL_INTERSECTION_OF,
    super::OWL_UNION_OF,
    super::OWL_COMPLEMENT_OF,
    super::OWL_ONE_OF,
    super::OWL_ON_PROPERTY,
    super::OWL_SOME_VALUES_FROM,
    super::OWL_ALL_VALUES_FROM,
    super::OWL_HAS_VALUE,
    super::OWL_MIN_CARDINALITY,
    super::OWL_MAX_CARDINALITY,
    super::OWL_CARDINALITY,
    super::OWL_MIN_QUALIFIED_CARDINALITY,
    super::OWL_MAX_QUALIFIED_CARDINALITY,
    super::OWL_QUALIFIED_CARDINALITY,
    super::OWL_ON_CLASS,
    "http://www.w3.org/2002/07/owl#members",
    "http://www.w3.org/1999/02/22-rdf-syntax-ns#first",
    "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest",
    medulla_types::ontology_iri!("reasoning#confidence"),
];

/// The named nodes of some triples, and which of them carry the inside of an expression.
#[derive(Default)]
struct Names {
    all: HashSet<String>,
    expressions: HashSet<String>,
}

impl Names {
    fn of<'t>(triples: impl Iterator<Item = &'t Triple>) -> Self {
        let mut names = Self::default();
        for triple in triples {
            if let NamedOrBlankNode::NamedNode(subject) = &triple.subject {
                if EXPRESSION_PREDICATES.contains(&triple.predicate.as_str()) {
                    names.expressions.insert(subject.as_str().to_string());
                }
                names.all.insert(subject.as_str().to_string());
            }
            if let Term::NamedNode(object) = &triple.object {
                names.all.insert(object.as_str().to_string());
            }
        }
        names
    }

    /// Can a class expression described on one side be read from the other?
    fn share_an_expression(&self, other: &Self) -> bool {
        !self.expressions.is_disjoint(&other.all) || !other.expressions.is_disjoint(&self.all)
    }
}

/// What each triple states, by the rendering the triples are ordered by.
#[derive(Default)]
struct Statements {
    /// TBox and role box.
    axioms: Vec<(String, DlOntology)>,
    /// ABox.
    assertions: Vec<(String, DlOntology)>,
}

impl Statements {
    fn of<'t>(triples: impl Iterator<Item = (&'t str, &'t Triple)> + Clone) -> Self {
        let all: Vec<Triple> = triples.clone().map(|(_, triple)| triple.clone()).collect();
        let idx = TripleIndex::build(&all);
        let mut statements = Self::default();
        for (key, triple) in triples {
            let mut stated = DlOntology::default();
            apply_dl_triple(&idx, &mut stated, triple);
            if is_assertion(&stated) {
                statements.assertions.push((key.to_string(), stated));
            } else if is_axiom(&stated) {
                statements.axioms.push((key.to_string(), stated));
            }
        }
        statements
    }
}

fn is_assertion(stated: &DlOntology) -> bool {
    !stated.individuals.is_empty()
}

fn is_axiom(stated: &DlOntology) -> bool {
    !(stated.gcis.is_empty()
        && stated.sub_roles.is_empty()
        && stated.transitive.is_empty()
        && stated.domains.is_empty()
        && stated.ranges.is_empty()
        && stated.disjoint_groups.is_empty())
}

/// The statements of both lists, each ordered by its key, as one ontology in the order the
/// union of their triples has.
fn merged<'s>(
    left: impl Iterator<Item = &'s (String, DlOntology)>,
    right: impl Iterator<Item = &'s (String, DlOntology)>,
) -> DlOntology {
    let mut out = DlOntology::default();
    let (mut left, mut right) = (left.peekable(), right.peekable());
    loop {
        let next = match (left.peek(), right.peek()) {
            (Some((a, _)), Some((b, _))) if a <= b => left.next(),
            (Some(_), None) => left.next(),
            _ => right.next(),
        };
        let Some((_, stated)) = next else {
            return out;
        };
        append(&mut out, stated);
    }
}

fn append(out: &mut DlOntology, stated: &DlOntology) {
    out.gcis.extend_from_slice(&stated.gcis);
    out.sub_roles.extend_from_slice(&stated.sub_roles);
    out.transitive.extend(stated.transitive.iter().cloned());
    out.abox_types.extend_from_slice(&stated.abox_types);
    out.abox_roles.extend_from_slice(&stated.abox_roles);
    out.same_as.extend_from_slice(&stated.same_as);
    out.different_from.extend_from_slice(&stated.different_from);
    out.individuals.extend(stated.individuals.iter().cloned());
    out.domains.extend_from_slice(&stated.domains);
    out.ranges.extend_from_slice(&stated.ranges);
    out.disjoint_groups
        .extend_from_slice(&stated.disjoint_groups);
}

/// The decided individuals of the core.
struct KeptGroups {
    groups: Vec<GroupVerdict>,
    /// The groups that carry each name of [`GroupVerdict::names`].
    by_name: HashMap<String, Vec<usize>>,
    /// The assertions of each group, by position.
    assertions: Vec<Vec<usize>>,
    /// The groups of each distinct signature.
    by_signature: Vec<(HashSet<String>, Vec<usize>)>,
    steps: u64,
}

/// See the module documentation.
pub struct KeptCore {
    names: Names,
    closure: owl::Reasoner,
    needs_tableau: bool,
    statements: Statements,
    cache: Arc<DecisionCache>,
    groups: KeptGroups,
}

/// The core together with some more triples. See the module documentation.
pub struct CoreExtension<'c> {
    core: &'c KeptCore,
    triples: Vec<Triple>,
    added: Statements,
    tbox: Arc<ModuleIndex>,
}

impl KeptCore {
    /// Analyse `triples`, each with its rendering, ordered by it and without duplicates.
    /// `None` when they have no model, or when the caller's work was interrupted
    /// ([`medulla_semantic_index::interrupt`]): a half-finished core is never kept.
    pub fn build(triples: &[(String, Triple)]) -> Option<Self> {
        let plain: Vec<Triple> = triples.iter().map(|(_, triple)| triple.clone()).collect();
        let statements = Statements::of(triples.iter().map(|(key, t)| (key.as_str(), t)));
        let cache = Arc::new(DecisionCache::new(
            ReasonerConfig::from_environment().decision_cache_entries,
        ));
        Some(Self {
            names: Names::of(plain.iter()),
            closure: owl::Reasoner::saturated_without_proofs(&plain)?,
            needs_tableau: needs_tableau(&plain),
            groups: KeptGroups::decide(&statements, &cache)?,
            statements,
            cache,
        })
    }

    /// The core with `added`, whose triples are ordered as the core's and are not in it.
    /// `None` when an axiom could span the two.
    pub fn extend(&self, added: &[(String, Triple)]) -> Option<CoreExtension<'_>> {
        let names = Names::of(added.iter().map(|(_, triple)| triple));
        if self.names.share_an_expression(&names) {
            return None;
        }
        let statements = Statements::of(added.iter().map(|(key, t)| (key.as_str(), t)));
        let tbox = merged(self.statements.axioms.iter(), statements.axioms.iter());
        Some(CoreExtension {
            core: self,
            triples: added.iter().map(|(_, triple)| triple.clone()).collect(),
            added: statements,
            tbox: Arc::new(ModuleIndex::build(&tbox)),
        })
    }
}

impl KeptGroups {
    fn decide(statements: &Statements, cache: &Arc<DecisionCache>) -> Option<Self> {
        let tbox = merged(statements.axioms.iter(), [].iter());
        let abox = merged(statements.assertions.iter(), [].iter());
        let prepared = Prepared::build(&abox, Arc::new(ModuleIndex::build(&tbox)));
        let meter = Rc::new(SearchBudget::unlimited(Arc::clone(cache)));
        let groups = prepared.verdicts(&meter);
        if groups.iter().any(|group| !group.consistent) {
            return None;
        }
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        let mut of_individual: HashMap<&String, usize> = HashMap::new();
        for (at, group) in groups.iter().enumerate() {
            for name in &group.names {
                by_name.entry(name.clone()).or_default().push(at);
            }
            of_individual.extend(group.individuals.iter().map(|name| (name, at)));
        }
        let mut assertions = vec![Vec::new(); groups.len()];
        for (at, (_, stated)) in statements.assertions.iter().enumerate() {
            let individual = stated.individuals.first()?;
            assertions[*of_individual.get(individual)?].push(at);
        }
        let mut signatures: BTreeMap<Vec<&String>, Vec<usize>> = BTreeMap::new();
        for (at, group) in groups.iter().enumerate() {
            let mut signature: Vec<&String> = group.signature.iter().collect();
            signature.sort_unstable();
            signatures.entry(signature).or_default().push(at);
        }
        let by_signature = signatures
            .into_values()
            .map(|members| (groups[members[0]].signature.clone(), members))
            .collect();
        Some(Self {
            steps: groups.iter().map(|group| group.steps).sum(),
            by_name,
            assertions,
            by_signature,
            groups,
        })
    }

    /// The groups whose module an axiom of `added` joins.
    fn reached_by(&self, added: &ModuleIndex) -> BTreeSet<usize> {
        self.by_signature
            .iter()
            .filter(|(signature, _)| !added.is_local_to(signature))
            .flat_map(|(_, members)| members.iter().copied())
            .collect()
    }

    fn named_by<'n>(&self, names: impl Iterator<Item = &'n String>) -> BTreeSet<usize> {
        names
            .filter_map(|name| self.by_name.get(name))
            .flatten()
            .copied()
            .collect()
    }
}

impl CoreExtension<'_> {
    /// Whether every class of the union is satisfiable: `consistent` of
    /// [`super::reason_dl_terminology`] over all triples together.
    pub fn is_coherent(&self) -> bool {
        let delta = owl::parse_ontology(&self.triples);
        self.core.closure.stays_consistent_with(delta) && self.tbox_has_a_model()
    }

    fn tbox_has_a_model(&self) -> bool {
        if !self.core.needs_tableau && !needs_tableau(&self.triples) {
            return true;
        }
        let meter = Rc::new(SearchBudget::unlimited(Arc::clone(&self.core.cache)));
        let empty = Prepared::build(&DlOntology::default(), Arc::clone(&self.tbox));
        empty.steps_to_accept(&meter).is_some()
    }

    /// The steps [`super::abox_consistency_within`] over all triples together spends to
    /// accept their individuals. `None` when it does not accept them within `budget`.
    pub fn accepted_individuals(&self, budget: DerivationBudget) -> Option<u64> {
        let kept = &self.core.groups;
        if self.core.statements.assertions.is_empty() && self.added.assertions.is_empty() {
            return None;
        }
        let own = merged(self.added.axioms.iter(), [].iter());
        let mut region = kept.reached_by(&ModuleIndex::build(&own));
        let individuals = self.added.assertions.iter();
        region.extend(kept.named_by(individuals.flat_map(|(_, stated)| &stated.individuals)));
        let prepared = loop {
            let prepared = self.prepare(kept, &region);
            let reached = kept.named_by(prepared.names().iter());
            if reached.is_subset(&region) {
                break prepared;
            }
            region.extend(reached);
        };
        let decided_again: u64 = region.iter().map(|&at| kept.groups[at].steps).sum();
        let untouched = kept.steps - decided_again;
        let rest = budget.max_steps().checked_sub(untouched)?;
        if prepared.is_empty() {
            return Some(untouched);
        }
        let meter = Rc::new(SearchBudget::limited(
            DerivationBudget::new(rest),
            Arc::clone(&self.core.cache),
        ));
        Some(untouched + prepared.steps_to_accept(&meter)?)
    }

    /// The added assertions with those of the `region`'s groups, in the order of the union.
    fn prepare(&self, kept: &KeptGroups, region: &BTreeSet<usize>) -> Prepared {
        let mut positions: Vec<usize> = region
            .iter()
            .flat_map(|&at| kept.assertions[at].iter().copied())
            .collect();
        positions.sort_unstable();
        let assertions = &self.core.statements.assertions;
        let abox = merged(
            positions.iter().map(|&at| &assertions[at]),
            self.added.assertions.iter(),
        );
        Prepared::build(&abox, Arc::clone(&self.tbox))
    }
}

#[cfg(test)]
mod tests {
    use medulla_rdf::mapping::parse_turtle;

    use super::*;
    use crate::tableau::{abox_consistency_within, reason_dl_terminology};

    const PREFIXES: &str = "@prefix ex: <http://example.org/> .\n\
        @prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
        @prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .\n\
        @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n";

    /// A role with a range, disjoint classes, a class that needs the tableau, a nominal, and
    /// individuals in groups of their own.
    const CORE: &str = "ex:Person rdfs:subClassOf ex:Agent .\n\
        ex:Tool rdfs:subClassOf ex:Thing .\n\
        ex:Agent owl:disjointWith ex:Thing .\n\
        ex:uses rdfs:range ex:Thing .\n\
        ex:Person rdfs:subClassOf [ rdf:type owl:Restriction ; owl:onProperty ex:boss ; \
            owl:maxCardinality \"1\"^^<http://www.w3.org/2001/XMLSchema#nonNegativeInteger> ] .\n\
        ex:Head owl:equivalentClass [ owl:oneOf ( ex:ann ) ] .\n\
        ex:ann rdf:type ex:Person .\n\
        ex:bob rdf:type ex:Person ; ex:boss ex:ann .\n\
        ex:drill rdf:type ex:Tool .\n\
        ex:saw rdf:type ex:Tool .\n\
        ex:door rdf:type ex:Opening .\n";

    const BUDGET: DerivationBudget = DerivationBudget::new(100_000);

    fn keyed(document: &str) -> Vec<(String, Triple)> {
        let parsed = parse_turtle(&format!("{PREFIXES}{document}")).unwrap();
        let triples = parsed
            .into_iter()
            .map(|triple| (triple.to_string(), triple));
        triples.collect::<BTreeMap<_, _>>().into_iter().collect()
    }

    fn union(core: &[(String, Triple)], added: &[(String, Triple)]) -> Vec<Triple> {
        let all: BTreeMap<_, _> = core.iter().chain(added).cloned().collect();
        all.into_values().collect()
    }

    /// The document's own triples: what a composition hands to [`KeptCore::extend`].
    fn beside(core: &[(String, Triple)], document: &str) -> Vec<(String, Triple)> {
        let held: HashSet<&String> = core.iter().map(|(key, _)| key).collect();
        let mut added = keyed(document);
        added.retain(|(key, _)| !held.contains(key));
        added
    }

    /// The verdicts of the extension, each checked against the reasoner over the whole.
    fn check(kept: &KeptCore, core: &[(String, Triple)], document: &str) -> (bool, bool) {
        let added = beside(core, document);
        let whole = union(core, &added);
        let extension = kept.extend(&added).expect("no axiom spans the two");
        let coherent = extension.is_coherent();
        assert_eq!(
            coherent,
            reason_dl_terminology(&whole).consistent,
            "{document}"
        );
        let steps = extension.accepted_individuals(BUDGET);
        let accepted = abox_consistency_within(&whole, BUDGET);
        assert_eq!(steps.is_some(), accepted == Ok(true), "{document}");
        if let Some(steps) = steps {
            let exactly = DerivationBudget::new(steps);
            assert_eq!(abox_consistency_within(&whole, exactly), Ok(true));
            assert_eq!(extension.accepted_individuals(exactly), Some(steps));
            let short = DerivationBudget::new(steps - 1);
            assert!(abox_consistency_within(&whole, short).is_err());
            assert_eq!(extension.accepted_individuals(short), None);
        }
        (coherent, steps.is_some())
    }

    /// Documents with the verdict of the classes and of the individuals.
    const DOCUMENTS: &[(&str, (bool, bool))] = &[
        ("ex:Robot rdfs:subClassOf ex:Tool .", (true, true)),
        ("ex:r2 rdf:type ex:Robot .", (true, true)),
        // Unsatisfiable only together with the core.
        (
            "ex:Cyborg rdfs:subClassOf ex:Person , ex:Tool .",
            (false, true),
        ),
        // A core individual named by an assertion.
        ("ex:drill rdf:type ex:Person .", (true, false)),
        ("ex:cid ex:uses ex:saw .", (true, true)),
        ("ex:cid ex:uses ex:ann .", (true, false)),
        // An axiom that reaches individuals the document does not name.
        ("ex:Tool owl:disjointWith ex:Tool .", (false, false)),
        ("ex:Opening rdfs:subClassOf ex:Tool .", (true, true)),
        // A nominal of the core and of the document.
        ("ex:dan rdf:type ex:Head , ex:Tool .", (true, false)),
        (
            "ex:Pick owl:equivalentClass [ owl:oneOf ( ex:saw ) ] . ex:eve rdf:type ex:Pick .",
            (true, true),
        ),
        // The range of the core transferred by an inverse of the document.
        (
            "ex:usedBy owl:inverseOf ex:uses . ex:Part rdfs:subClassOf ex:Agent , \
             [ owl:onProperty ex:usedBy ; owl:someValuesFrom ex:Agent ] .",
            (false, true),
        ),
        // A range, a part of a role and a chain that the document adds to a role of the core.
        (
            "ex:uses rdfs:range ex:Agent . ex:cid ex:uses ex:saw .",
            (true, false),
        ),
        (
            "ex:grips rdfs:subPropertyOf ex:uses . ex:cid ex:grips ex:ann .",
            (true, false),
        ),
        // The individuals are judged without chains, over the whole as here.
        (
            "ex:uses owl:propertyChainAxiom ( ex:has ex:part ) . \
             ex:cid ex:has ex:eve . ex:eve ex:part ex:ann .",
            (true, true),
        ),
    ];

    // spec: MEDULLA-TYPED-PACKS-R051.3
    #[test]
    fn an_extension_gives_the_verdict_and_the_steps_of_the_whole() {
        let core = keyed(CORE);
        let kept = KeptCore::build(&core).unwrap();
        for (document, expected) in DOCUMENTS {
            assert_eq!(check(&kept, &core, document), *expected, "{document}");
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R051.3
    #[test]
    fn no_extension_changes_the_answer_for_a_later_one() {
        let core = keyed(CORE);
        let kept = KeptCore::build(&core).unwrap();
        let answers =
            |documents: &mut dyn Iterator<Item = &'static (&'static str, (bool, bool))>| {
                let mut answers: Vec<_> = documents
                    .map(|(document, _)| {
                        let extension = kept.extend(&beside(&core, document)).unwrap();
                        let steps = extension.accepted_individuals(BUDGET);
                        (*document, extension.is_coherent(), steps)
                    })
                    .collect();
                answers.sort();
                answers
            };
        let forward = answers(&mut DOCUMENTS.iter());
        assert_eq!(answers(&mut DOCUMENTS.iter().rev()), forward);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| assert_eq!(answers(&mut DOCUMENTS.iter()), forward));
            }
        });
    }

    // spec: MEDULLA-TYPED-PACKS-R051.3
    #[test]
    fn a_class_expression_that_spans_core_and_document_is_declined() {
        let core = keyed("ex:Pair owl:unionOf ( ex:A ex:B ) .");
        let kept = KeptCore::build(&core).unwrap();
        assert!(kept
            .extend(&keyed("ex:One rdfs:subClassOf ex:Pair ."))
            .is_none());
        assert!(kept
            .extend(&keyed("ex:One rdfs:subClassOf ex:A ."))
            .is_some());
        let plain = keyed("ex:One rdfs:subClassOf ex:Late .");
        let kept = KeptCore::build(&plain).unwrap();
        assert!(kept
            .extend(&keyed("ex:Late owl:complementOf ex:One ."))
            .is_none());
    }

    // spec: MEDULLA-TYPED-PACKS-R051.3
    #[test]
    fn an_interrupted_or_contradictory_core_is_not_kept() {
        use medulla_semantic_index::interrupt::scoped;
        let core = keyed(CORE);
        assert!(scoped(|| true, || KeptCore::build(&core)).is_none());
        let contradictory = format!("{CORE} ex:ann rdf:type ex:Tool .");
        assert!(KeptCore::build(&keyed(&contradictory)).is_none());
        let kept = KeptCore::build(&core).unwrap();
        let added = beside(&core, "ex:Robot rdfs:subClassOf ex:Tool .");
        let interrupted = scoped(|| true, || kept.extend(&added).unwrap().is_coherent());
        assert!(!interrupted, "an unfinished closure accepts nothing");
        assert!(kept.extend(&added).unwrap().is_coherent());
    }
}
