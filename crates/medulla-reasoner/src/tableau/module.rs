//! Locality-based module extraction for the tableau.
//!
//! The syntactic **bottom (⊥) locality module** of Cuenca Grau, Horrocks, Kazakov and
//! Sattler (*Modular Reuse of Ontologies*, JAIR 2008). For a signature Σ the module `M`
//! of an ontology `O` is the least subset of the axioms such that every axiom outside it
//! is ⊥-local with respect to `Σ ∪ sig(M)`: it is satisfied by every interpretation that
//! reads each symbol outside that signature as empty. Two facts carry the soundness of
//! reasoning over `M` instead of `O`:
//!
//! * `M` and `O` entail the same axioms over `Σ ∪ sig(M)` (inseparability), so a
//!   subsumption, an instance check or a consistency check whose symbols lie in that
//!   signature has the same answer over `M`;
//! * a class `A` that is satisfiable has every entailed super-class `B` inside
//!   `sig(M_A)`: a model of `M_A` with `A` non-empty and every other symbol emptied is a
//!   model of `O`, and `B` is empty in it.
//!
//! Each axiom is judged by the evaluator below, a sufficient condition for locality;
//! keeping a local axiom is always sound, so imprecision costs only module size. A nominal
//! `{a}` is never empty, and the individual names an axiom mentions are tracked so the
//! ABox grouping in [`super::abox`] can tell which independent parts of an ABox share a
//! nominal (the one construct that stops a disjoint union of models from being a model).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use super::{Dl, DlOntology};

/// One TBox or role-box axiom of the ontology, by position in its list.
#[derive(Clone, Copy, Debug)]
enum Unit {
    /// `C ⊑ D`: `gcis[i]`.
    Gci(usize),
    /// `∃p.⊤ ⊑ D`: `domains[i]`.
    Domain(usize),
    /// `⊤ ⊑ ∀p.R`: `ranges[i]`.
    Range(usize),
    /// `r ⊑ s`: `sub_roles[i]`.
    SubRole(usize),
    /// `r ∘ r ⊑ r`: the `i`-th transitive role in the set's order.
    Transitive(usize),
    /// At most one member per node label: `disjoint_groups[i]`.
    Group(usize),
}

struct Axiom {
    unit: Unit,
    /// Class and role names the axiom mentions.
    symbols: Vec<String>,
    /// Individual (nominal) names the axiom mentions.
    nominals: Vec<String>,
    /// Class names the axiom can conclude: the ones in positive position of `¬C ⊔ D`.
    derives: Vec<String>,
}

/// How many signatures' modules one index remembers before it starts again.
const MODULE_MEMO_LIMIT: usize = 8192;

/// The locality index of one ontology's TBox and role box: built once, queried for the
/// module of any signature. It owns its TBox, so one index is shared (by [`Arc`]) by
/// every call over the same terminology, whichever thread asks.
pub(super) struct ModuleIndex {
    /// The TBox and role box only: no ABox.
    ont: DlOntology,
    transitive: Vec<String>,
    axioms: Vec<Axiom>,
    by_symbol: HashMap<String, Vec<usize>>,
    /// Axioms that are not local even with an empty signature (a globally unsatisfiable
    /// core, or a nominal-forced constraint): in every module.
    always: Vec<usize>,
    cache: Mutex<HashMap<Vec<String>, Arc<Module>>>,
}

/// The ⊥-locality module of a signature.
pub(super) struct Module {
    /// Axiom indices, ascending (so the restricted ontology keeps the original order).
    members: Vec<usize>,
    /// Every class and role name of the module's axioms.
    used: HashSet<String>,
    /// Every class name some axiom of the module can conclude.
    derived: HashSet<String>,
    /// Individual names the module's axioms mention.
    pub(super) nominals: BTreeSet<String>,
    /// The TBox and role box of the module, as an ontology with no ABox.
    pub(super) tbox: DlOntology,
    /// Digest of the axioms' content (not their indices), computed on first use.
    digest: OnceLock<String>,
}

impl Module {
    /// A digest of the module's axioms: equal for equal content, whichever ontology the
    /// module was cut from, so a decision keyed by it is valid across calls.
    pub(super) fn digest(&self) -> &str {
        self.digest
            .get_or_init(|| super::decision_cache::digest(&[&format!("{:?}", self.tbox)]))
    }

    /// Does any axiom of the module mention this class or role?
    pub(super) fn uses(&self, symbol: &str) -> bool {
        self.used.contains(symbol)
    }

    /// Every class and role name of the module's axioms.
    pub(super) fn signature(&self) -> &HashSet<String> {
        &self.used
    }

    /// Can any axiom of the module conclude membership of this class? A class that no
    /// axiom concludes and no assertion names is empty in some model of the module (every
    /// axiom is monotone in the classes it only reads), so nothing is an instance of it.
    pub(super) fn derives(&self, class: &str) -> bool {
        self.derived.contains(class)
    }

    /// The same axioms, by identity.
    pub(super) fn same_axioms(&self, other: &Module) -> bool {
        self.members == other.members
    }
}

impl ModuleIndex {
    /// Index the TBox and role box of `ont`; its ABox is not read.
    pub(super) fn build(ont: &DlOntology) -> Self {
        let owned = DlOntology {
            gcis: ont.gcis.clone(),
            sub_roles: ont.sub_roles.clone(),
            transitive: ont.transitive.clone(),
            domains: ont.domains.clone(),
            ranges: ont.ranges.clone(),
            disjoint_groups: ont.disjoint_groups.clone(),
            ..DlOntology::default()
        };
        let ont = &owned;
        let mut axioms = Vec::new();
        let transitive: Vec<String> = ont.transitive.iter().cloned().collect();
        let mut push = |unit: Unit, symbols: Vec<String>, nominals: Vec<String>, derives| {
            axioms.push(Axiom {
                unit,
                symbols,
                nominals,
                derives,
            });
        };
        for (i, (c, d)) in ont.gcis.iter().enumerate() {
            let (mut s, mut n) = (BTreeSet::new(), BTreeSet::new());
            concept_symbols(c, &mut s, &mut n);
            concept_symbols(d, &mut s, &mut n);
            let mut derives = BTreeSet::new();
            positive_atoms(d, true, &mut derives);
            positive_atoms(c, false, &mut derives);
            push(
                Unit::Gci(i),
                s.into_iter().collect(),
                n.into_iter().collect(),
                derives.into_iter().collect(),
            );
        }
        for (i, (role, class)) in ont.domains.iter().enumerate() {
            let (mut s, mut n) = (BTreeSet::from([role.clone()]), BTreeSet::new());
            concept_symbols(class, &mut s, &mut n);
            let mut derives = BTreeSet::new();
            positive_atoms(class, true, &mut derives);
            push(
                Unit::Domain(i),
                s.into_iter().collect(),
                n.into_iter().collect(),
                derives.into_iter().collect(),
            );
        }
        for (i, (role, class)) in ont.ranges.iter().enumerate() {
            let (mut s, mut n) = (BTreeSet::from([role.clone()]), BTreeSet::new());
            concept_symbols(class, &mut s, &mut n);
            let mut derives = BTreeSet::new();
            positive_atoms(class, true, &mut derives);
            push(
                Unit::Range(i),
                s.into_iter().collect(),
                n.into_iter().collect(),
                derives.into_iter().collect(),
            );
        }
        for (i, (r, s)) in ont.sub_roles.iter().enumerate() {
            push(
                Unit::SubRole(i),
                vec![r.clone(), s.clone()],
                Vec::new(),
                Vec::new(),
            );
        }
        for (i, role) in transitive.iter().enumerate() {
            push(
                Unit::Transitive(i),
                vec![role.clone()],
                Vec::new(),
                Vec::new(),
            );
        }
        for (i, group) in ont.disjoint_groups.iter().enumerate() {
            let (mut s, mut n) = (BTreeSet::new(), BTreeSet::new());
            for member in group {
                concept_symbols(member, &mut s, &mut n);
            }
            push(
                Unit::Group(i),
                s.into_iter().collect(),
                n.into_iter().collect(),
                Vec::new(),
            );
        }
        let mut by_symbol: HashMap<String, Vec<usize>> = HashMap::new();
        for (id, axiom) in axioms.iter().enumerate() {
            for symbol in &axiom.symbols {
                by_symbol.entry(symbol.clone()).or_default().push(id);
            }
        }
        let mut index = Self {
            ont: owned,
            transitive,
            axioms,
            by_symbol,
            always: Vec::new(),
            cache: Mutex::default(),
        };
        let empty = HashSet::new();
        index.always = (0..index.axioms.len())
            .filter(|&id| !index.is_local(id, &empty))
            .collect();
        index
    }

    /// The module of `signature` (class and role names), memoised by signature.
    pub(super) fn module<'s>(&self, signature: impl IntoIterator<Item = &'s str>) -> Arc<Module> {
        let mut seeds: Vec<String> = signature.into_iter().map(str::to_string).collect();
        seeds.sort();
        seeds.dedup();
        // A poisoned lock leaves the memo alone: it only saves an extraction.
        if let Some(hit) = self
            .cache
            .lock()
            .ok()
            .and_then(|memo| memo.get(&seeds).cloned())
        {
            return hit;
        }
        // Extract outside the lock so a long extraction never blocks another caller.
        let module = Arc::new(self.extract(&seeds));
        if let Ok(mut memo) = self.cache.lock() {
            if memo.len() >= MODULE_MEMO_LIMIT {
                memo.clear();
            }
            memo.insert(seeds, Arc::clone(&module));
        }
        module
    }

    /// Is every axiom of this index local with respect to `signature`? Then it adds nothing
    /// to a module that has this signature.
    pub(super) fn is_local_to(&self, signature: &HashSet<String>) -> bool {
        (0..self.axioms.len()).all(|id| self.is_local(id, signature))
    }

    fn extract(&self, seeds: &[String]) -> Module {
        let mut sig: HashSet<String> = seeds.iter().cloned().collect();
        let mut taken = vec![false; self.axioms.len()];
        let mut queue: Vec<String> = seeds.to_vec();
        for &id in &self.always {
            self.take(id, &mut taken, &mut sig, &mut queue);
        }
        while let Some(symbol) = queue.pop() {
            let Some(ids) = self.by_symbol.get(&symbol) else {
                continue;
            };
            for &id in ids {
                if !taken[id] && !self.is_local(id, &sig) {
                    self.take(id, &mut taken, &mut sig, &mut queue);
                }
            }
        }
        let members: Vec<usize> = (0..taken.len()).filter(|&id| taken[id]).collect();
        let nominals = members
            .iter()
            .flat_map(|&id| self.axioms[id].nominals.iter().cloned())
            .collect();
        let used = members
            .iter()
            .flat_map(|&id| self.axioms[id].symbols.iter().cloned())
            .collect();
        let derived = members
            .iter()
            .flat_map(|&id| self.axioms[id].derives.iter().cloned())
            .collect();
        let tbox = self.restrict(&members);
        Module {
            members,
            used,
            derived,
            nominals,
            tbox,
            digest: OnceLock::new(),
        }
    }

    /// Put an axiom in the module and its names in the signature.
    fn take(
        &self,
        id: usize,
        taken: &mut [bool],
        sig: &mut HashSet<String>,
        queue: &mut Vec<String>,
    ) {
        taken[id] = true;
        for symbol in &self.axioms[id].symbols {
            if sig.insert(symbol.clone()) {
                queue.push(symbol.clone());
            }
        }
    }

    fn restrict(&self, members: &[usize]) -> DlOntology {
        let mut tbox = DlOntology::default();
        for &id in members {
            match self.axioms[id].unit {
                Unit::Gci(i) => tbox.gcis.push(self.ont.gcis[i].clone()),
                Unit::Domain(i) => tbox.domains.push(self.ont.domains[i].clone()),
                Unit::Range(i) => tbox.ranges.push(self.ont.ranges[i].clone()),
                Unit::SubRole(i) => tbox.sub_roles.push(self.ont.sub_roles[i].clone()),
                Unit::Transitive(i) => {
                    tbox.transitive.insert(self.transitive[i].clone());
                }
                Unit::Group(i) => tbox
                    .disjoint_groups
                    .push(self.ont.disjoint_groups[i].clone()),
            }
        }
        tbox
    }

    /// Is the axiom ⊥-local with respect to `sig`?
    fn is_local(&self, id: usize, sig: &HashSet<String>) -> bool {
        match self.axioms[id].unit {
            Unit::Gci(i) => {
                let (c, d) = &self.ont.gcis[i];
                is_bottom(c, sig) || is_top(d, sig)
            }
            Unit::Domain(i) => {
                let (role, class) = &self.ont.domains[i];
                !sig.contains(role) || is_top(class, sig)
            }
            Unit::Range(i) => {
                let (role, class) = &self.ont.ranges[i];
                !sig.contains(role) || is_top(class, sig)
            }
            Unit::SubRole(i) => !sig.contains(&self.ont.sub_roles[i].0),
            Unit::Transitive(i) => !sig.contains(&self.transitive[i]),
            Unit::Group(i) => {
                // Pairwise `Cᵢ ⊓ Cⱼ ⊑ ⊥`: local when at most one member is in the signature.
                self.ont.disjoint_groups[i]
                    .iter()
                    .filter(|member| !is_bottom(member, sig))
                    .nth(1)
                    .is_none()
            }
        }
    }
}

/// Does the concept denote ∅ when every symbol outside `sig` is empty?
fn is_bottom(concept: &Dl, sig: &HashSet<String>) -> bool {
    match concept {
        Dl::Bottom => true,
        Dl::Atom(name) => !sig.contains(name),
        Dl::Not(inner) => is_top(inner, sig),
        Dl::And(parts) => parts.iter().any(|part| is_bottom(part, sig)),
        Dl::Or(parts) => parts.iter().all(|part| is_bottom(part, sig)),
        Dl::Some(role, filler) => !sig.contains(role) || is_bottom(filler, sig),
        Dl::Min(n, role, filler) => *n > 0 && (!sig.contains(role) || is_bottom(filler, sig)),
        Dl::Top | Dl::All(..) | Dl::Max(..) | Dl::Nominal(_) => false,
    }
}

/// Does the concept denote the whole domain when every symbol outside `sig` is empty?
fn is_top(concept: &Dl, sig: &HashSet<String>) -> bool {
    match concept {
        Dl::Top => true,
        Dl::Not(inner) => is_bottom(inner, sig),
        Dl::And(parts) => parts.iter().all(|part| is_top(part, sig)),
        Dl::Or(parts) => parts.iter().any(|part| is_top(part, sig)),
        Dl::All(role, filler) => !sig.contains(role) || is_top(filler, sig),
        Dl::Max(_, role, filler) => !sig.contains(role) || is_bottom(filler, sig),
        Dl::Min(n, ..) => *n == 0,
        Dl::Bottom | Dl::Atom(_) | Dl::Some(..) | Dl::Nominal(_) => false,
    }
}

/// The class names in positive position of `concept` (`positive`) or of its negation
/// (`!positive`). A filler under `≤` is in the opposite position: more of it only breaks the
/// restriction.
fn positive_atoms(concept: &Dl, positive: bool, out: &mut BTreeSet<String>) {
    match concept {
        Dl::Top | Dl::Bottom | Dl::Nominal(_) => {}
        Dl::Atom(name) => {
            if positive {
                out.insert(name.clone());
            }
        }
        Dl::Not(inner) => positive_atoms(inner, !positive, out),
        Dl::And(parts) | Dl::Or(parts) => parts
            .iter()
            .for_each(|part| positive_atoms(part, positive, out)),
        Dl::Some(_, filler) | Dl::All(_, filler) | Dl::Min(_, _, filler) => {
            positive_atoms(filler, positive, out);
        }
        Dl::Max(_, _, filler) => positive_atoms(filler, !positive, out),
    }
}

/// The class and role names (`symbols`) and the individual names (`nominals`) of a concept.
pub(super) fn concept_symbols(
    concept: &Dl,
    symbols: &mut BTreeSet<String>,
    nominals: &mut BTreeSet<String>,
) {
    match concept {
        Dl::Top | Dl::Bottom => {}
        Dl::Atom(name) => {
            symbols.insert(name.clone());
        }
        Dl::Nominal(name) => {
            nominals.insert(name.clone());
        }
        Dl::Not(inner) => concept_symbols(inner, symbols, nominals),
        Dl::And(parts) | Dl::Or(parts) => parts
            .iter()
            .for_each(|part| concept_symbols(part, symbols, nominals)),
        Dl::Some(role, filler)
        | Dl::All(role, filler)
        | Dl::Min(_, role, filler)
        | Dl::Max(_, role, filler) => {
            symbols.insert(role.clone());
            concept_symbols(filler, symbols, nominals);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use medulla_rdf::mapping::parse_turtle;

    use super::super::abox::{classify_instances_for, whole_ontology_consistent};
    use super::super::{
        classify_dl, concept_sat, is_consistent, is_subsumed, named_concept, parse_dl_ontology,
        DlOntology,
    };
    use super::*;

    const PRE: &str = r#"
@prefix ex:  <http://example.org/> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix rdfs:<http://www.w3.org/2000/01/rdf-schema#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
"#;

    /// A TBox with a hierarchy, disjointness, a cardinality definition, reasoning by cases,
    /// a nominal (`∃heldOn.{mon}`), a functional and a transitive role, a domain, a range
    /// and unrelated classes the questions never reach.
    const TBOX: &str = r#"
ex:Animal rdfs:subClassOf ex:LivingThing .
ex:Dog rdfs:subClassOf ex:Animal .
ex:Cat rdfs:subClassOf ex:Animal .
ex:Dog owl:disjointWith ex:Cat .
ex:Pet owl:equivalentClass [ owl:intersectionOf ( ex:Animal
    [ a owl:Restriction ; owl:onProperty ex:ownedBy ;
      owl:minCardinality "1"^^xsd:nonNegativeInteger ] ) ] .
ex:Parent rdfs:subClassOf [ owl:unionOf ( ex:Mother ex:Father ) ] .
ex:Mother rdfs:subClassOf ex:Person .
ex:Father rdfs:subClassOf ex:Person .
ex:Meeting rdfs:subClassOf [ a owl:Restriction ; owl:onProperty ex:heldOn ; owl:hasValue ex:mon ] .
ex:Unsat rdfs:subClassOf ex:Dog , ex:Cat .
ex:hasSpouse a owl:FunctionalProperty .
ex:partOf a owl:TransitiveProperty .
ex:memberOf rdfs:subPropertyOf ex:partOf .
ex:ownedBy rdfs:range ex:Person .
ex:ownedBy rdfs:domain ex:Animal .
ex:Car rdfs:subClassOf ex:Vehicle .
ex:Truck rdfs:subClassOf ex:Car .
ex:Invoice rdfs:subClassOf [ a owl:Restriction ; owl:onProperty ex:billedTo ;
    owl:someValuesFrom ex:Customer ] .
ex:Customer rdfs:subClassOf [ owl:complementOf ex:Vehicle ] .
"#;

    const ABOX: &str = r#"
ex:rex a ex:Dog .
ex:rex ex:ownedBy ex:ann .
ex:tom a ex:Cat .
ex:p a ex:Parent .
ex:standup a ex:Meeting .
ex:review a ex:Meeting .
ex:truck1 a ex:Truck .
ex:acme a ex:Customer .
"#;

    fn ontology(body: &str) -> DlOntology {
        parse_dl_ontology(&parse_turtle(&format!("{PRE}{TBOX}{body}")).unwrap())
    }

    /// The whole-ontology answers: one completion graph over every TBox axiom and every
    /// individual, with no module and no grouping.
    fn whole_instances(ont: &DlOntology) -> BTreeMap<String, BTreeSet<String>> {
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for individual in &ont.individuals {
            for class in &ont.classes {
                let mut refuted = ont.clone();
                refuted
                    .abox_types
                    .push((individual.clone(), named_concept(class).negate()));
                if !whole_ontology_consistent(&refuted) {
                    out.entry(individual.clone())
                        .or_default()
                        .insert(class.clone());
                }
            }
        }
        out
    }

    fn whole_subsumed(ont: &DlOntology, sub: &str, sup: &str) -> bool {
        !concept_sat(ont, vec![named_concept(sub), named_concept(sup).negate()])
    }

    // spec: MEDULLA-FEDERATED-QUERY-R010.1
    #[test]
    fn module_decisions_equal_whole_ontology_decisions() {
        let ont = ontology(ABOX);
        assert!(whole_ontology_consistent(&ont));
        assert!(is_consistent(&ont));

        // Every subsumption between named classes, and every unsatisfiability.
        for sub in &ont.classes {
            for sup in &ont.classes {
                assert_eq!(
                    is_subsumed(&ont, sub, sup),
                    whole_subsumed(&ont, sub, sup),
                    "{sub} ⊑ {sup}"
                );
            }
        }
        // The classification built on per-class modules is the pairwise whole answer.
        let nothing = "<http://www.w3.org/2002/07/owl#Nothing>";
        for (class, subsumers) in classify_dl(&ont) {
            for other in &ont.classes {
                assert_eq!(
                    subsumers.contains(other),
                    whole_subsumed(&ont, &class, other),
                    "{class} ⊑ {other}"
                );
            }
            assert_eq!(
                subsumers.contains(nothing),
                whole_subsumed(&ont, &class, nothing)
            );
        }

        // Every instance membership.
        assert_eq!(
            classify_instances_for(&ont, &ont.classes),
            whole_instances(&ont)
        );
        let rex = "<http://example.org/rex>";
        let dog = "<http://example.org/Dog>";
        let animal = "<http://example.org/Animal>";
        let by_module = classify_instances_for(&ont, &ont.classes);
        assert!(by_module[rex].contains(dog) && by_module[rex].contains(animal));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R010.3
    #[test]
    fn a_warm_decision_cache_changes_no_answer() {
        use super::super::abox::{classify_with_consistency, Prepared};
        use super::super::decision_cache::DecisionCache;
        use std::sync::Arc;
        // The cache is this test's own: no other test can warm, cool or resize it.
        let cache = Arc::new(DecisionCache::new(64));
        let classify = |ont: &DlOntology| {
            let prepared = Prepared::build(ont, Arc::new(ModuleIndex::build(ont)));
            classify_with_consistency(ont, &ont.classes, &cache, &prepared)
        };
        let ont = ontology(ABOX);
        let cold = classify(&ont);
        assert!(
            cache.consistency_len() > 0,
            "the cold run stored its decisions"
        );
        let warm = classify(&ont);
        assert_eq!(
            cold, warm,
            "a warm cache answers what a cold search answered"
        );
        assert_eq!(warm.0, whole_instances(&ont));
        assert!(warm.1);
        // A changed assertion is a different decision, not a stale hit: a cat that is
        // also a dog is inconsistent, though every other piece is still cached.
        let clash = ontology(&format!("{ABOX}ex:tom a ex:Dog .\n"));
        assert!(!classify(&clash).1);
        assert!(classify(&ont).1);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R010.1
    #[test]
    fn parts_sharing_a_nominal_are_decided_together() {
        // Two unconnected individuals whose universal restrictions both land on the one
        // `mon` element: consistent apart, inconsistent together.
        let together = ontology(
            r#"
ex:a a [ owl:intersectionOf ( ex:Meeting
    [ a owl:Restriction ; owl:onProperty ex:heldOn ; owl:allValuesFrom ex:Weekday ] ) ] .
ex:b a [ owl:intersectionOf ( ex:Meeting
    [ a owl:Restriction ; owl:onProperty ex:heldOn ;
      owl:allValuesFrom [ owl:complementOf ex:Weekday ] ] ) ] .
"#,
        );
        assert!(!whole_ontology_consistent(&together));
        assert!(!is_consistent(&together));
        for half in [
            "ex:a a [ owl:intersectionOf ( ex:Meeting [ a owl:Restriction ; owl:onProperty ex:heldOn ; owl:allValuesFrom ex:Weekday ] ) ] .",
            "ex:b a [ owl:intersectionOf ( ex:Meeting [ a owl:Restriction ; owl:onProperty ex:heldOn ; owl:allValuesFrom [ owl:complementOf ex:Weekday ] ] ) ] .",
        ] {
            let alone = ontology(half);
            assert!(whole_ontology_consistent(&alone));
            assert!(is_consistent(&alone));
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R010.1
    #[test]
    fn an_inconsistent_part_entails_every_membership() {
        let ont = ontology("ex:rex a ex:Dog , ex:Cat . ex:tom a ex:Cat .");
        assert!(!whole_ontology_consistent(&ont));
        assert!(!is_consistent(&ont));
        assert_eq!(
            classify_instances_for(&ont, &ont.classes),
            whole_instances(&ont)
        );
    }

    /// A question over a signature leaves the unrelated axioms out of its module, and a
    /// class that the question names pulls in what defines it.
    // spec: MEDULLA-FEDERATED-QUERY-R010.1
    #[test]
    fn the_module_keeps_what_the_signature_reaches_and_nothing_else() {
        let ont = ontology("");
        let index = ModuleIndex::build(&ont);
        let module = index.module(["<http://example.org/Dog>"]);
        assert!(module.uses("<http://example.org/Animal>"));
        assert!(module.uses("<http://example.org/LivingThing>"));
        assert!(!module.uses("<http://example.org/Truck>"));
        assert!(!module.uses("<http://example.org/Invoice>"));
        assert!(module.tbox.gcis.len() < ont.gcis.len());
    }
}
