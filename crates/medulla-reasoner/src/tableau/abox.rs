//! ABox reasoning for the tableau: independent components and a search budget.
//!
//! **Components.** Individuals that no role assertion, `sameAs` or `differentFrom`
//! connects cannot constrain each other unless the TBox names individuals (a nominal).
//! Without nominals, the ABox is consistent iff each connected component is (a model is
//! the disjoint union of the components' models), and an individual's instance
//! memberships depend only on its own component. Deciding one completion graph per
//! component instead of one graph holding every individual is the standard ABox
//! partitioning optimisation; it is what makes the core corpus's 1 379 individuals
//! decidable at all. With a nominal anywhere, everything is one component.
//!
//! **Budget.** A [`SearchBudget`] is charged once per deterministic rule round and once
//! per explored branch, across every branch and component of one decision, so a
//! schema-entry check fails closed with [`BudgetExhausted`] instead of running for an
//! unbounded time (the tableau is exponential in the worst case).

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use oxrdf::{NamedOrBlankNode, Term, Triple};

use super::decision_cache::DecisionCache;
use super::engine::TableauReasoner;
use super::module::{concept_symbols, Module, ModuleIndex};
use super::{build_tbox, parse_dl_ontology, Completion, Dl, DlOntology, RoleInfo};
use crate::owl::{BudgetExhausted, DerivationBudget};

/// Search steps charged across every branch of one decision (shared by the clones of a
/// completion graph).
pub(super) struct SearchBudget {
    used: Cell<u64>,
    limit: Option<u64>,
    exhausted: Cell<bool>,
    /// The decisions of the reasoner instance this search runs for.
    cache: Arc<DecisionCache>,
}

impl Default for SearchBudget {
    /// An unlimited search that remembers nothing: for the decisions that are not worth
    /// keeping (a probe, a model rebuilt for one question).
    fn default() -> Self {
        Self::unlimited(Arc::new(DecisionCache::new(0)))
    }
}

impl SearchBudget {
    pub(super) fn unlimited(cache: Arc<DecisionCache>) -> Self {
        Self {
            used: Cell::new(0),
            limit: None,
            exhausted: Cell::new(false),
            cache,
        }
    }

    pub(super) fn limited(budget: DerivationBudget, cache: Arc<DecisionCache>) -> Self {
        Self {
            limit: Some(budget.max_steps()),
            ..Self::unlimited(cache)
        }
    }

    /// The steps charged so far.
    pub(super) fn steps(&self) -> u64 {
        self.used.get()
    }

    /// Charge `steps` at once, as a decision that cost that many did when it was searched:
    /// the budget is exhausted exactly when the search itself would have run it out, so a
    /// cached decision answers as a fresh one does under the same limit.
    fn replay(&self, steps: u64) {
        let total = self.used.get().saturating_add(steps);
        if self.limit.is_some_and(|limit| total > limit) {
            self.exhausted.set(true);
            self.used.set(self.limit.unwrap_or(total));
        } else {
            self.used.set(total);
        }
    }

    /// Charge one search step; `false` once the budget is spent.
    pub(super) fn charge(&self) -> bool {
        if self.limit.is_some_and(|limit| self.used.get() >= limit)
            || medulla_semantic_index::interrupt::due(self.used.get())
        {
            self.exhausted.set(true);
            return false;
        }
        self.used.set(self.used.get() + 1);
        true
    }
}

/// Why [`super::TableauReasoner::check_pack_ontology`] refused a document set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BoundedCheckRefusal {
    /// A named class is unsatisfiable (`witness` is its IRI), or the individual
    /// assertions have no model (`witness` is the least individual of the first
    /// inconsistent ABox component, or `owl:Thing` for an unsatisfiable TBox).
    Inconsistent { witness: String },
    /// The deterministic step budget ran out before a verdict.
    BudgetExceeded { steps: u64 },
}

/// The bounded reasoning check for ontology that is about to ENTER a graph (pack
/// import G14, EH-355 ruling (c)): the EL⁺/RL classification (no unsatisfiable named
/// class) and then the full-ABox tableau, each within `max_steps` deterministic steps —
/// the same verdict on every host.
pub(super) fn check_pack_ontology(
    reasoner: &TableauReasoner,
    triples: &[Triple],
    max_steps: u64,
) -> Result<(), BoundedCheckRefusal> {
    if explicit_subclass_pairs_exceed(triples, max_steps) {
        return Err(BoundedCheckRefusal::BudgetExceeded { steps: max_steps });
    }
    let budget = DerivationBudget::new(max_steps);
    let exceeded = |_: BudgetExhausted| BoundedCheckRefusal::BudgetExceeded { steps: max_steps };
    let classification = crate::owl::Reasoner::from_triples(triples)
        .classify_within(budget)
        .map_err(exceeded)?;
    let witness = match classification.unsatisfiable.first() {
        Some(class) => Some(class.clone()),
        None => {
            let ontology = parse_dl_ontology(triples);
            let prepared = reasoner.prepare(&ontology);
            inconsistency_within(budget, &reasoner.cache, &prepared).map_err(exceeded)?
        }
    };
    match witness {
        Some(witness) => Err(BoundedCheckRefusal::Inconsistent { witness }),
        None => Ok(()),
    }
}

/// Each distinct reachable pair of named classes requires one subsumption fact in
/// the EL completion (including pairs asserted directly). Count only pairs forced
/// by explicit subclass edges; other OWL axioms may add steps, never remove these.
/// Stop as soon as this lower bound proves the classification budget insufficient.
fn explicit_subclass_pairs_exceed(triples: &[Triple], max_steps: u64) -> bool {
    let (edges, node_count) = explicit_subclass_graph(triples);
    if (edges.len() as u64).saturating_mul(node_count.saturating_sub(1) as u64) <= max_steps {
        return false;
    }
    let mut pairs = 0_u64;
    for start in edges.keys() {
        if reachable_pairs_exceed(&edges, start, &mut pairs, max_steps) {
            return true;
        }
    }
    false
}

fn explicit_subclass_graph(triples: &[Triple]) -> (BTreeMap<&str, Vec<&str>>, usize) {
    const SUBCLASS_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
    let mut edges: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut nodes = HashSet::new();
    for triple in triples {
        if triple.predicate.as_str() != SUBCLASS_OF {
            continue;
        }
        let (NamedOrBlankNode::NamedNode(sub), Term::NamedNode(sup)) =
            (&triple.subject, &triple.object)
        else {
            continue;
        };
        edges.entry(sub.as_str()).or_default().push(sup.as_str());
        nodes.extend([sub.as_str(), sup.as_str()]);
    }
    (edges, nodes.len())
}

fn reachable_pairs_exceed<'a>(
    edges: &BTreeMap<&'a str, Vec<&'a str>>,
    start: &'a str,
    pairs: &mut u64,
    max_steps: u64,
) -> bool {
    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([start]);
    seen.insert(start);
    while let Some(class) = queue.pop_front() {
        for &sup in edges.get(class).into_iter().flatten() {
            if seen.insert(sup) {
                queue.push_back(sup);
                *pairs += 1;
                if *pairs > max_steps {
                    return true;
                }
            }
        }
    }
    false
}

/// The first inconsistent ABox component's least individual (`owl:Thing` for an
/// unsatisfiable TBox with no ABox), within the budget.
pub(super) fn inconsistency_within(
    budget: DerivationBudget,
    cache: &Arc<DecisionCache>,
    prepared: &Prepared,
) -> Result<Option<String>, BudgetExhausted> {
    let meter = Rc::new(SearchBudget::limited(budget, Arc::clone(cache)));
    let witness = first_inconsistency(&meter, prepared);
    if meter.exhausted.get() {
        return Err(BudgetExhausted {
            max_steps: budget.max_steps(),
        });
    }
    Ok(witness)
}

/// Every group of interacting individuals must be consistent; stops at the first that
/// is not (or when the budget is spent).
pub(super) fn consistent_with(meter: &Rc<SearchBudget>, prepared: &Prepared) -> bool {
    first_inconsistency(meter, prepared).is_none()
}

fn first_inconsistency(meter: &Rc<SearchBudget>, prepared: &Prepared) -> Option<String> {
    let index = &prepared.index;
    if index.parts.is_empty() {
        // No ABox: one anonymous `⊤` node detects a globally unsatisfiable TBox, which is
        // an entailment over the empty signature and so lives in its module.
        let tbox = index.tbox.module([]);
        let consistent = decide(&tbox.tbox, &BTreeSet::new(), meter).consistent;
        return (!consistent).then(|| "<http://www.w3.org/2002/07/owl#Thing>".to_string());
    }
    prepared
        .groups
        .iter()
        .find(|group| !index.decide(group, meter).consistent)
        .map(|group| group.individuals.first().cloned().unwrap_or_default())
}

/// One independent part of the ABox: its individuals and the ontology restricted to
/// their assertions and to the locality module of what they mention.
#[cfg(test)]
pub(super) struct Component {
    pub(super) individuals: BTreeSet<String>,
    pub(super) ontology: DlOntology,
}

/// One group of [`Prepared`] as a caller that keeps verdicts sees it.
pub(super) struct GroupVerdict {
    /// Every individual of the group.
    pub(super) individuals: BTreeSet<String>,
    /// Every name through which another part of an ABox can constrain the group: its
    /// individuals and the nominals of its assertions and of its module.
    pub(super) names: BTreeSet<String>,
    /// The class and role names of its assertions and of its module's axioms.
    pub(super) signature: HashSet<String>,
    pub(super) consistent: bool,
    /// The search steps the decision costs.
    pub(super) steps: u64,
}

impl Prepared {
    /// Whether there is no individual at all.
    pub(super) fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// The names of every group: see [`GroupVerdict::names`].
    pub(super) fn names(&self) -> BTreeSet<String> {
        let groups = self.groups.iter();
        groups.flat_map(|group| self.index.names(group)).collect()
    }

    /// Decide every group on its own. Ends at the first that has no model, or when the
    /// budget of `meter` is spent.
    pub(super) fn verdicts(&self, meter: &Rc<SearchBudget>) -> Vec<GroupVerdict> {
        let mut out = Vec::with_capacity(self.groups.len());
        for group in &self.groups {
            let before = meter.steps();
            let consistent = self.index.decide(group, meter).consistent;
            out.push(GroupVerdict {
                individuals: group.individuals.clone(),
                names: self.index.names(group),
                signature: self.index.signature(group),
                consistent: consistent && !meter.exhausted.get(),
                steps: meter.steps() - before,
            });
            if !consistent || meter.exhausted.get() {
                break;
            }
        }
        out
    }

    /// The steps that deciding every group costs, or `None` when one has no model or the
    /// budget is spent first.
    pub(super) fn steps_to_accept(&self, meter: &Rc<SearchBudget>) -> Option<u64> {
        let before = meter.steps();
        let accepted = consistent_with(meter, self) && !meter.exhausted.get();
        accepted.then(|| meter.steps() - before)
    }
}

/// The ABox's independent groups, ordered by their least individual. Empty when the
/// ABox is.
#[cfg(test)]
pub(super) fn components(ont: &DlOntology) -> Vec<Component> {
    let index = AboxIndex::build(ont, Arc::new(ModuleIndex::build(ont)));
    index
        .partition()
        .iter()
        .map(|group| Component {
            individuals: group.individuals.clone(),
            ontology: index.ontology(group),
        })
        .collect()
}

/// One connected piece of the ABox: individuals joined by a role assertion, `sameAs` or
/// `differentFrom`, with their assertions and the names they mention.
struct Part {
    individuals: BTreeSet<String>,
    types: Vec<(String, Dl)>,
    roles: Vec<(String, String, String)>,
    same_as: Vec<(String, String)>,
    different_from: Vec<(String, String)>,
    /// Class and role names of the assertions.
    signature: BTreeSet<String>,
    /// Whether an assertion's concept names an individual (a nominal).
    nominal: bool,
    /// Individuals of the part, and individuals its assertions and its TBox module name
    /// as nominals: two parts interact only through a name they share.
    names: BTreeSet<String>,
}

/// A set of parts that can constrain each other, with the module their signature selects.
struct Group {
    members: Vec<usize>,
    individuals: BTreeSet<String>,
    module: Arc<Module>,
}

/// The locality index of the TBox and the ABox cut into [`Part`]s.
///
/// An ABox with no nominal is decided per connected part (a model is the disjoint union
/// of the parts' models). A nominal is the one construct a disjoint union does not
/// preserve, so parts that mention a common individual name — through their own
/// assertions or through the TBox module their signature selects — are decided together;
/// every other part of the ABox, and every TBox axiom that is local to the group's
/// signature, is left out of the decision (inseparability of a locality module).
pub(super) struct AboxIndex {
    tbox: Arc<ModuleIndex>,
    parts: Vec<Part>,
    /// Name → the parts that mention it.
    owners: HashMap<String, Vec<usize>>,
}

/// The ABox of one ontology cut into parts and grouped, over a shared TBox index: what a
/// decision needs besides the budget. It depends only on the ontology's content, so a
/// reasoner builds it once per immutable core and every later call reuses it.
pub(super) struct Prepared {
    index: AboxIndex,
    groups: Vec<Group>,
}

impl Prepared {
    pub(super) fn build(ont: &DlOntology, tbox: Arc<ModuleIndex>) -> Self {
        let index = AboxIndex::build(ont, tbox);
        let groups = index.partition();
        Self { index, groups }
    }
}

impl AboxIndex {
    fn build(ont: &DlOntology, tbox: Arc<ModuleIndex>) -> Self {
        let parts = parts(ont);
        let mut owners: HashMap<String, Vec<usize>> = HashMap::new();
        for (id, part) in parts.iter().enumerate() {
            let module = tbox.module(part.signature.iter().map(String::as_str));
            for name in part.names.iter().chain(&module.nominals) {
                let list = owners.entry(name.clone()).or_default();
                if list.last() != Some(&id) {
                    list.push(id);
                }
            }
        }
        Self {
            tbox,
            parts,
            owners,
        }
    }

    /// The parts that interact with `seeds` once `extra` class names are also in play:
    /// the fixed point of "share a nominal name with the module of the group's signature".
    fn closure(&self, seeds: impl IntoIterator<Item = usize>, extra: &[&str]) -> Group {
        let mut members: BTreeSet<usize> = seeds.into_iter().collect();
        loop {
            let signature: BTreeSet<String> = members
                .iter()
                .flat_map(|&id| self.parts[id].signature.iter().cloned())
                .chain(extra.iter().map(|name| (*name).to_string()))
                .collect();
            let module = self.tbox.module(signature.iter().map(String::as_str));
            let mut grew = false;
            let names = module
                .nominals
                .iter()
                .chain(members.iter().flat_map(|&id| &self.parts[id].names));
            let reached: Vec<usize> = names
                .filter_map(|name| self.owners.get(name))
                .flatten()
                .copied()
                .collect();
            for id in reached {
                grew |= members.insert(id);
            }
            if !grew {
                let individuals = members
                    .iter()
                    .flat_map(|&id| self.parts[id].individuals.iter().cloned())
                    .collect();
                return Group {
                    members: members.into_iter().collect(),
                    individuals,
                    module,
                };
            }
        }
    }

    /// Can the group be cut into pieces decided separately? Not when a nominal is in
    /// play: it is the one construct a disjoint union of models does not preserve.
    fn independent(&self, group: &Group) -> bool {
        group.module.nominals.is_empty() && group.members.iter().all(|&id| !self.parts[id].nominal)
    }

    /// Does an assertion of the group's parts name this class or role?
    fn mentions(&self, group: &Group, name: &str) -> bool {
        group
            .members
            .iter()
            .any(|&id| self.parts[id].signature.contains(name))
    }

    /// Disjoint groups covering every part, each closed under interaction.
    fn partition(&self) -> Vec<Group> {
        let count = self.parts.len();
        let mut parent: Vec<usize> = (0..count).collect();
        fn find(parent: &mut [usize], mut i: usize) -> usize {
            while parent[i] != i {
                parent[i] = parent[parent[i]];
                i = parent[i];
            }
            i
        }
        loop {
            let mut merged = false;
            let mut classes: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
            for id in 0..count {
                let root = find(&mut parent, id);
                classes.entry(root).or_default().push(id);
            }
            for members in classes.values() {
                let group = self.closure(members.iter().copied(), &[]);
                for &other in &group.members {
                    let (a, b) = (find(&mut parent, members[0]), find(&mut parent, other));
                    if a != b {
                        let (keep, drop) = if a < b { (a, b) } else { (b, a) };
                        parent[drop] = keep;
                        merged = true;
                    }
                }
            }
            if !merged {
                return classes
                    .values()
                    .map(|members| self.closure(members.iter().copied(), &[]))
                    .collect();
            }
        }
    }

    /// Decide the group over its module and its assertions.
    fn decide(&self, group: &Group, meter: &Rc<SearchBudget>) -> Verdict {
        Verdict::decide(
            &self.ontology(group),
            group.module.digest(),
            self.independent(group),
            meter,
        )
    }

    fn names(&self, group: &Group) -> BTreeSet<String> {
        let parts = group.members.iter().flat_map(|&id| &self.parts[id].names);
        parts.chain(&group.module.nominals).cloned().collect()
    }

    fn signature(&self, group: &Group) -> HashSet<String> {
        let parts = group.members.iter();
        parts
            .flat_map(|&id| &self.parts[id].signature)
            .chain(group.module.signature())
            .cloned()
            .collect()
    }

    /// The group's decision ontology: its module and its assertions.
    fn ontology(&self, group: &Group) -> DlOntology {
        let mut ontology = group.module.tbox.clone();
        for &id in &group.members {
            let part = &self.parts[id];
            ontology.abox_types.extend(part.types.iter().cloned());
            ontology.abox_roles.extend(part.roles.iter().cloned());
            ontology.same_as.extend(part.same_as.iter().cloned());
            ontology
                .different_from
                .extend(part.different_from.iter().cloned());
        }
        ontology.individuals = group.individuals.clone();
        ontology
    }
}

/// The ABox cut into connected parts, ordered by least individual.
fn parts(ont: &DlOntology) -> Vec<Part> {
    let individuals = mentioned_individuals(ont);
    let mut parent: BTreeMap<String, String> =
        individuals.iter().map(|i| (i.clone(), i.clone())).collect();
    let links = ont
        .abox_roles
        .iter()
        .map(|(a, _, b)| (a, b))
        .chain(ont.same_as.iter().map(|(a, b)| (a, b)))
        .chain(ont.different_from.iter().map(|(a, b)| (a, b)));
    for (a, b) in links {
        let (ra, rb) = (root(&parent, a), root(&parent, b));
        let (keep, drop) = if ra <= rb { (ra, rb) } else { (rb, ra) };
        parent.insert(drop, keep);
    }
    let mut parts: BTreeMap<String, Part> = BTreeMap::new();
    let part_of = |parts: &mut BTreeMap<String, Part>, individual: &str| -> String {
        let key = root(&parent, individual);
        parts.entry(key.clone()).or_insert_with(|| Part {
            individuals: BTreeSet::new(),
            types: Vec::new(),
            roles: Vec::new(),
            same_as: Vec::new(),
            different_from: Vec::new(),
            signature: BTreeSet::new(),
            nominal: false,
            names: BTreeSet::new(),
        });
        key
    };
    for individual in &individuals {
        let key = part_of(&mut parts, individual);
        let part = parts.get_mut(&key).expect("part was just ensured");
        part.individuals.insert(individual.clone());
        part.names.insert(individual.clone());
    }
    for (a, concept) in &ont.abox_types {
        let key = part_of(&mut parts, a);
        let part = parts.get_mut(&key).expect("part was just ensured");
        part.types.push((a.clone(), concept.clone()));
        let mut nominals = BTreeSet::new();
        concept_symbols(concept, &mut part.signature, &mut nominals);
        part.nominal |= !nominals.is_empty();
        part.names.extend(nominals);
    }
    for (a, role, b) in &ont.abox_roles {
        let key = part_of(&mut parts, a);
        let part = parts.get_mut(&key).expect("part was just ensured");
        part.roles.push((a.clone(), role.clone(), b.clone()));
        part.signature.insert(role.clone());
    }
    for (a, b) in &ont.same_as {
        let key = part_of(&mut parts, a);
        let part = parts.get_mut(&key).expect("part was just ensured");
        part.same_as.push((a.clone(), b.clone()));
    }
    for (a, b) in &ont.different_from {
        let key = part_of(&mut parts, a);
        let part = parts.get_mut(&key).expect("part was just ensured");
        part.different_from.push((a.clone(), b.clone()));
    }
    parts.into_values().collect()
}

fn root(parent: &BTreeMap<String, String>, individual: &str) -> String {
    let mut current = individual.to_string();
    while let Some(next) = parent.get(&current).filter(|next| **next != current) {
        current = next.clone();
    }
    current
}

fn mentioned_individuals(ont: &DlOntology) -> BTreeSet<String> {
    let mut inds = ont.individuals.clone();
    inds.extend(ont.abox_types.iter().map(|(a, _)| a.clone()));
    for (a, _, b) in &ont.abox_roles {
        inds.extend([a.clone(), b.clone()]);
    }
    for (a, b) in ont.same_as.iter().chain(&ont.different_from) {
        inds.extend([a.clone(), b.clone()]);
    }
    inds
}

/// One decided component: its verdict and, when consistent, the clash-free complete
/// completion graph the search ended in, with each individual's node.
struct Decided {
    consistent: bool,
    model: Completion,
    node_of: HashMap<String, usize>,
}

impl Decided {
    /// Can `individual : class` be entailed? Not when the model is a complete
    /// clash-free completion whose node for `individual` lacks `class`: its canonical
    /// interpretation (an atom holds exactly where it is in the label) is a model of the
    /// component in which the individual is not a `class`. A graph cut off by the node
    /// cap is not complete and prunes nothing.
    fn may_entail(&self, individual: &str, class: &str) -> bool {
        let concept = super::named_concept(class);
        if concept == Dl::Top || self.model.nodes.len() >= super::NODE_CAP {
            return true;
        }
        let node = self.model.find(self.node_of[individual]);
        self.model.nodes[node].label.contains(&concept)
    }
}

/// Decide one component: one nominal root per individual (its asserted types, role
/// edges and same/different constraints), or — for an empty ABox — a single anonymous
/// `⊤` node, which detects a globally unsatisfiable TBox.
fn decide(ont: &DlOntology, individuals: &BTreeSet<String>, meter: &Rc<SearchBudget>) -> Decided {
    let mut comp = Completion::new(Rc::new(build_tbox(ont)), Rc::new(RoleInfo::build(ont)));
    comp.budget = Rc::clone(meter);
    let mut node_of: HashMap<String, usize> = HashMap::new();
    if individuals.is_empty() {
        comp.add_node(BTreeSet::from([Dl::Top]), BTreeSet::new(), None);
    }
    for ind in individuals {
        let node = comp.add_node(BTreeSet::new(), BTreeSet::from([ind.clone()]), None);
        node_of.insert(ind.clone(), node);
    }
    for (a, c) in &ont.abox_types {
        comp.add_label(node_of[a], c.clone().nnf());
    }
    for (a, r, b) in &ont.abox_roles {
        comp.add_edge(node_of[a], r.clone(), node_of[b]);
    }
    for (a, b) in &ont.same_as {
        comp.union(node_of[a], node_of[b]);
    }
    for (a, b) in &ont.different_from {
        comp.neq.push((node_of[a], node_of[b]));
    }
    let consistent = comp.expand();
    Decided {
        consistent,
        model: comp,
        node_of,
    }
}

/// The `candidates` that are entailed to be `class` by the piece's ontology, appended to
/// `out`. An individual is entailed iff the ontology with `individual : ¬class` has no
/// model. All candidates are refuted together first: one model with none of them in the
/// class shows that none is entailed; otherwise the set is halved until single
/// individuals are decided.
fn entailed_instances<'a>(
    ont: &DlOntology,
    individuals: &BTreeSet<String>,
    candidates: &[&'a String],
    class: &str,
    meter: &Rc<SearchBudget>,
    out: &mut Vec<&'a String>,
) {
    if candidates.is_empty() {
        return;
    }
    let mut refuted = ont.clone();
    let negation = super::named_concept(class).negate();
    refuted.abox_types.extend(
        candidates
            .iter()
            .map(|individual| ((*individual).clone(), negation.clone())),
    );
    if decide(&refuted, individuals, meter).consistent {
        return;
    }
    if let [only] = candidates {
        out.push(only);
        return;
    }
    let (first, second) = candidates.split_at(candidates.len() / 2);
    entailed_instances(ont, individuals, first, class, meter, out);
    entailed_instances(ont, individuals, second, class, meter, out);
}

/// A part of a group that no other part can constrain, with its decision.
struct Piece {
    /// The individuals decided: all of the piece, or the one representative of a shared piece.
    individuals: BTreeSet<String>,
    /// Every individual the piece stands for. Several lone individuals that carry the same
    /// assertions are one shared piece: with no nominal in play, an individual's decisions
    /// depend on its assertions and not on its name.
    members: Vec<String>,
    /// Does the piece stand for more than the decided individuals?
    shared: bool,
    ontology: DlOntology,
    /// Class and role names of the piece's assertions.
    signature: BTreeSet<String>,
    /// Digest of everything the piece's decisions depend on: its TBox module and its
    /// assertions. A cached decision is valid for any piece with the same key.
    key: String,
    /// The completion graph, built when a decision needs it (a cached decision does not).
    decided: std::cell::OnceCell<Decided>,
}

impl Piece {
    /// The piece's decided completion graph, searching for it on first use.
    ///
    /// The steps of this search were charged to the meter when the piece's consistency was
    /// decided or replayed from the cache, so it runs under a meter of its own and charges
    /// the shared one nothing; if it is interrupted, the shared meter is marked spent.
    fn model(&self, meter: &Rc<SearchBudget>) -> &Decided {
        self.decided.get_or_init(|| {
            let own = Rc::new(SearchBudget::default());
            let model = decide(&self.ontology, &self.individuals, &own);
            if own.exhausted.get() {
                meter.exhausted.set(true);
            }
            model
        })
    }
}

/// Digest of a piece's assertions and individuals.
fn assertions_digest(piece: &DlOntology) -> String {
    super::decision_cache::digest(&[&format!(
        "{:?}|{:?}|{:?}|{:?}|{:?}",
        piece.abox_types, piece.abox_roles, piece.same_as, piece.different_from, piece.individuals
    )])
}

/// The decision of one group: consistent iff every piece is.
struct Verdict {
    consistent: bool,
    pieces: Vec<Piece>,
}

impl Verdict {
    /// Decide the group's ontology. An `independent` group (no nominal in play) is cut
    /// into pieces ([`split`]) and each is decided on its own: a model of the group is
    /// the disjoint union of the pieces' models, and an individual's memberships follow
    /// from its piece. Otherwise the group is one piece. Stops at the first inconsistent
    /// piece, whose verdict is the group's.
    fn decide(
        ontology: &DlOntology,
        tbox: &str,
        independent: bool,
        meter: &Rc<SearchBudget>,
    ) -> Self {
        let cut = if independent {
            split(ontology)
        } else {
            vec![(ontology.individuals.clone(), ontology.clone())]
        };
        let mut verdict = Self {
            consistent: true,
            pieces: Vec::with_capacity(cut.len()),
        };
        // Lone individuals with identical assertions, by those assertions.
        let mut lone: HashMap<String, usize> = HashMap::new();
        for (individuals, piece) in cut {
            let lone_key = (independent && is_lone(&piece)).then(|| {
                let mut concepts: Vec<&Dl> = piece.abox_types.iter().map(|(_, c)| c).collect();
                concepts.sort();
                format!("{concepts:?}")
            });
            if let Some(&at) = lone_key.as_ref().and_then(|key| lone.get(key)) {
                verdict.pieces[at].members.extend(individuals);
                verdict.pieces[at].shared = true;
                continue;
            }
            let key = super::decision_cache::digest(&[tbox, &assertions_digest(&piece)]);
            let decided = std::cell::OnceCell::new();
            let consistent = match meter.cache.consistency(&key) {
                Some((consistent, steps)) => {
                    meter.replay(steps);
                    consistent
                }
                None => {
                    let before = meter.steps();
                    let model = decide(&piece, &individuals, meter);
                    let consistent = model.consistent;
                    if !meter.exhausted.get() {
                        let steps = meter.steps() - before;
                        meter
                            .cache
                            .store_consistency(key.clone(), consistent, steps);
                    }
                    let _ = decided.set(model);
                    consistent
                }
            };
            let mut signature = BTreeSet::new();
            let mut nominals = BTreeSet::new();
            for (_, concept) in &piece.abox_types {
                concept_symbols(concept, &mut signature, &mut nominals);
            }
            signature.extend(piece.abox_roles.iter().map(|(_, role, _)| role.clone()));
            if let Some(lone_key) = lone_key {
                lone.insert(lone_key, verdict.pieces.len());
            }
            verdict.pieces.push(Piece {
                members: individuals.iter().cloned().collect(),
                individuals,
                shared: false,
                ontology: piece,
                signature,
                key,
                decided,
            });
            if !consistent {
                verdict.consistent = false;
                break;
            }
        }
        verdict
    }
}

/// A single individual with class assertions only.
fn is_lone(piece: &DlOntology) -> bool {
    piece.individuals.len() == 1
        && piece.abox_roles.is_empty()
        && piece.same_as.is_empty()
        && piece.different_from.is_empty()
}

/// Cut a group's ontology into pieces no assertion links, each with the TBox. An
/// individual-to-individual link carries information only through a role some restriction
/// reaches (`∃`, `∀`, a number restriction, a transitive role, on the role or a
/// super-role): along any other role an edge adds only the domain of its source and the
/// range of its target to their labels, so it is replaced by those two assertions and
/// no longer links. `sameAs` and `differentFrom` always link.
fn split(ont: &DlOntology) -> Vec<(BTreeSet<String>, DlOntology)> {
    let mut restricted: HashSet<String> = ont.transitive.iter().cloned().collect();
    let concepts = ont
        .gcis
        .iter()
        .flat_map(|(c, d)| [c, d])
        .chain(ont.domains.iter().map(|(_, class)| class))
        .chain(ont.ranges.iter().map(|(_, class)| class))
        .chain(ont.abox_types.iter().map(|(_, class)| class));
    for concept in concepts {
        restricted_roles(concept, &mut restricted);
    }
    let supers = RoleInfo::build(ont).super_roles;
    let flows = |role: &str| {
        restricted.contains(role)
            || supers
                .get(role)
                .is_some_and(|all| all.iter().any(|sup| restricted.contains(sup)))
    };
    let consequences = |role: &str| -> (Vec<Dl>, Vec<Dl>) {
        let chain: Vec<&str> = std::iter::once(role)
            .chain(supers.get(role).into_iter().flatten().map(String::as_str))
            .collect();
        let pick = |table: &[(String, Dl)]| -> Vec<Dl> {
            table
                .iter()
                .filter(|(name, _)| chain.contains(&name.as_str()))
                .map(|(_, class)| class.clone())
                .collect()
        };
        (pick(&ont.domains), pick(&ont.ranges))
    };

    let mut types: BTreeSet<(String, Dl)> = ont.abox_types.iter().cloned().collect();
    let mut links: Vec<(&String, &String)> = Vec::new();
    let mut edges: Vec<&(String, String, String)> = Vec::new();
    for edge in &ont.abox_roles {
        let (a, role, b) = edge;
        if flows(role) {
            links.push((a, b));
            edges.push(edge);
        } else {
            let (domains, ranges) = consequences(role);
            types.extend(domains.into_iter().map(|class| (a.clone(), class)));
            types.extend(ranges.into_iter().map(|class| (b.clone(), class)));
        }
    }
    links.extend(ont.same_as.iter().map(|(a, b)| (a, b)));
    links.extend(ont.different_from.iter().map(|(a, b)| (a, b)));

    let mut parent: BTreeMap<String, String> = ont
        .individuals
        .iter()
        .map(|i| (i.clone(), i.clone()))
        .collect();
    for (a, b) in links {
        let (ra, rb) = (root(&parent, a), root(&parent, b));
        let (keep, drop) = if ra <= rb { (ra, rb) } else { (rb, ra) };
        parent.insert(drop, keep);
    }
    let tbox = DlOntology {
        gcis: ont.gcis.clone(),
        sub_roles: ont.sub_roles.clone(),
        transitive: ont.transitive.clone(),
        domains: ont.domains.clone(),
        ranges: ont.ranges.clone(),
        disjoint_groups: ont.disjoint_groups.clone(),
        ..DlOntology::default()
    };
    let mut pieces: BTreeMap<String, DlOntology> = BTreeMap::new();
    for individual in &ont.individuals {
        let piece = pieces
            .entry(root(&parent, individual))
            .or_insert_with(|| tbox.clone());
        piece.individuals.insert(individual.clone());
    }
    for (a, class) in types {
        pieces
            .get_mut(&root(&parent, &a))
            .expect("every asserted individual has a piece")
            .abox_types
            .push((a, class));
    }
    for edge in edges {
        pieces
            .get_mut(&root(&parent, &edge.0))
            .expect("every asserted individual has a piece")
            .abox_roles
            .push(edge.clone());
    }
    for (a, b) in &ont.same_as {
        pieces
            .get_mut(&root(&parent, a))
            .expect("every asserted individual has a piece")
            .same_as
            .push((a.clone(), b.clone()));
    }
    for (a, b) in &ont.different_from {
        pieces
            .get_mut(&root(&parent, a))
            .expect("every asserted individual has a piece")
            .different_from
            .push((a.clone(), b.clone()));
    }
    pieces
        .into_values()
        .map(|piece| (piece.individuals.clone(), piece))
        .collect()
}

/// The roles a concept restricts (`∃`, `∀`, `≥`, `≤`).
fn restricted_roles(concept: &Dl, out: &mut HashSet<String>) {
    match concept {
        Dl::Top | Dl::Bottom | Dl::Atom(_) | Dl::Nominal(_) => {}
        Dl::Not(inner) => restricted_roles(inner, out),
        Dl::And(parts) | Dl::Or(parts) => parts.iter().for_each(|part| restricted_roles(part, out)),
        Dl::Some(role, filler)
        | Dl::All(role, filler)
        | Dl::Min(_, role, filler)
        | Dl::Max(_, role, filler) => {
            out.insert(role.clone());
            restricted_roles(filler, out);
        }
    }
}

/// The whole ontology decided as one completion graph over every individual: the
/// reference the module-based decisions are compared with.
#[cfg(test)]
pub(super) fn whole_ontology_consistent(ont: &DlOntology) -> bool {
    decide(ont, &mentioned_individuals(ont), &Rc::default()).consistent
}

/// Instance classification against `target_classes`, one group at a time: an
/// individual's memberships follow from its own group (the others are consistent and
/// share no nominal with it), over the locality module of the group's signature and the
/// class asked about. An inconsistent ontology entails every membership.
pub(super) fn classify_instances_for(
    ont: &DlOntology,
    target_classes: &BTreeSet<String>,
) -> BTreeMap<String, BTreeSet<String>> {
    let prepared = Prepared::build(ont, Arc::new(ModuleIndex::build(ont)));
    let cache = Arc::new(DecisionCache::new(0));
    classify_with_consistency(ont, target_classes, &cache, &prepared).0
}

/// [`classify_instances_for`] and the consistency of the whole ontology, from the same
/// group decisions (each group is decided once).
pub(super) fn classify_with_consistency(
    ont: &DlOntology,
    target_classes: &BTreeSet<String>,
    cache: &Arc<DecisionCache>,
    prepared: &Prepared,
) -> (BTreeMap<String, BTreeSet<String>>, bool) {
    let meter = Rc::new(SearchBudget::unlimited(Arc::clone(cache)));
    let index = &prepared.index;
    let mut decided: Vec<(&Group, Verdict)> = Vec::new();
    for group in &prepared.groups {
        let verdict = index.decide(group, &meter);
        if !verdict.consistent {
            // An inconsistent ontology entails every membership.
            let everything = ont
                .individuals
                .iter()
                .filter(|_| !target_classes.is_empty())
                .map(|individual| (individual.clone(), target_classes.clone()))
                .collect();
            return (everything, false);
        }
        decided.push((group, verdict));
    }
    if index.parts.is_empty()
        && !decide(&index.tbox.module([]).tbox, &BTreeSet::new(), &meter).consistent
    {
        // No ABox, and no model of the TBox itself.
        return (BTreeMap::new(), false);
    }
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (group, verdict) in &decided {
        let asked: BTreeSet<&String> = group.individuals.intersection(&ont.individuals).collect();
        if asked.is_empty() {
            continue;
        }
        for class in target_classes {
            let concept = super::named_concept(class);
            let extended = index.closure(group.members.iter().copied(), &[class.as_str()]);
            let reachable = extended.module.derives(class) || index.mentions(&extended, class);
            if concept != Dl::Top && !reachable {
                // No axiom reachable from the group's signature concludes the class and
                // no assertion names it: it is empty in some model of the group.
                continue;
            }
            let reuse =
                extended.members == group.members && extended.module.same_axioms(&group.module);
            let extended_verdict;
            let verdict = if reuse {
                verdict
            } else {
                let extended_ontology = index.ontology(&extended);
                extended_verdict = Verdict::decide(
                    &extended_ontology,
                    extended.module.digest(),
                    index.independent(&extended),
                    &meter,
                );
                &extended_verdict
            };
            for piece in &verdict.pieces {
                let decided_for: Vec<&String> = if piece.shared {
                    piece.individuals.iter().collect()
                } else {
                    piece
                        .individuals
                        .iter()
                        .filter(|individual| asked.contains(individual))
                        .collect()
                };
                if decided_for.is_empty() {
                    continue;
                }
                if !piece.signature.contains(class.as_str()) {
                    let mut seeds: Vec<&str> = piece.signature.iter().map(String::as_str).collect();
                    seeds.push(class);
                    if concept != Dl::Top && !index.tbox.module(seeds).derives(class) {
                        continue;
                    }
                }
                // The decision depends on the piece's content, the class and the
                // individuals asked, and on nothing else.
                let asked_names: Vec<&str> = decided_for.iter().map(|name| name.as_str()).collect();
                let entailed_key =
                    super::decision_cache::digest(&[&piece.key, class, &asked_names.join("\u{1}")]);
                let entailed: Vec<&String> = match meter.cache.entailed(&entailed_key) {
                    Some((names, steps)) => {
                        meter.replay(steps);
                        decided_for
                            .into_iter()
                            .filter(|individual| names.contains(individual))
                            .collect()
                    }
                    None => {
                        let model = piece.model(&meter);
                        let candidates: Vec<&String> = decided_for
                            .into_iter()
                            .filter(|individual| model.may_entail(individual, class))
                            .collect();
                        let before = meter.steps();
                        let mut entailed = Vec::new();
                        entailed_instances(
                            &piece.ontology,
                            &piece.individuals,
                            &candidates,
                            class,
                            &meter,
                            &mut entailed,
                        );
                        if !meter.exhausted.get() {
                            meter.cache.store_entailed(
                                entailed_key,
                                entailed.iter().map(|name| (*name).clone()).collect(),
                                meter.steps() - before,
                            );
                        }
                        entailed
                    }
                };
                if entailed.is_empty() {
                    continue;
                }
                let holders: Vec<&String> = if piece.shared {
                    piece
                        .members
                        .iter()
                        .filter(|individual| asked.contains(individual))
                        .collect()
                } else {
                    entailed
                };
                for individual in holders {
                    out.entry(individual.clone())
                        .or_default()
                        .insert(class.clone());
                }
            }
        }
    }
    (out, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(local: &str) -> Dl {
        Dl::Atom(format!("<http://example.org/{local}>"))
    }

    fn ind(local: &str) -> String {
        format!("<http://example.org/{local}>")
    }

    /// Two unconnected individuals are two components; a role edge joins them.
    #[test]
    fn unconnected_individuals_are_decided_separately() {
        let mut ont = DlOntology::default();
        ont.abox_types.push((ind("a"), atom("A")));
        ont.abox_types.push((ind("b"), atom("B")));
        ont.abox_types.push((ind("c"), atom("C")));
        ont.abox_roles
            .push((ind("a"), "<http://example.org/r>".to_string(), ind("b")));
        let parts = components(&ont);
        let members: Vec<Vec<String>> = parts
            .iter()
            .map(|p| p.individuals.iter().cloned().collect())
            .collect();
        assert_eq!(members, vec![vec![ind("a"), ind("b")], vec![ind("c")]]);
        assert_eq!(parts[1].ontology.abox_types, vec![(ind("c"), atom("C"))]);
    }

    /// A clash inside one component makes the whole ABox inconsistent.
    #[test]
    fn one_inconsistent_component_makes_the_abox_inconsistent() {
        let mut ont = DlOntology::default();
        ont.gcis.push((atom("A"), atom("B").negate()));
        ont.abox_types.push((ind("x"), atom("C")));
        ont.abox_types.push((ind("y"), atom("A")));
        ont.abox_types.push((ind("y"), atom("B")));
        assert!(!super::super::is_consistent(&ont));
        ont.abox_types.pop();
        assert!(super::super::is_consistent(&ont));
    }

    /// A nominal in the TBox can identify individuals across components, so the ABox
    /// stays one component.
    #[test]
    fn a_nominal_keeps_the_abox_in_one_component() {
        let mut ont = DlOntology::default();
        ont.gcis.push((atom("A"), Dl::Nominal(ind("only"))));
        ont.abox_types.push((ind("x"), atom("A")));
        ont.abox_types.push((ind("y"), atom("A")));
        ont.different_from.push((ind("x"), ind("y")));
        assert_eq!(components(&ont).len(), 1);
        assert!(!super::super::is_consistent(&ont));
    }

    /// The pack check names what is wrong: an unsatisfiable class, an inconsistent
    /// individual, or a spent budget.
    // spec: MEDULLA-FEDERATED-QUERY-R001
    #[test]
    fn check_pack_ontology_reports_a_typed_refusal() {
        let ttl = |body: &str| {
            medulla_rdf::mapping::parse_turtle(&format!(
                "@prefix ex: <http://example.org/> .\n\
                 @prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
                 @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n{body}"
            ))
            .unwrap()
        };
        let clean = ttl("ex:A rdfs:subClassOf ex:B . ex:x a ex:A .");
        assert_eq!(super::super::check_pack_ontology(&clean, 10_000), Ok(()));

        let unsat = ttl("ex:A rdfs:subClassOf ex:B, ex:C . ex:B owl:disjointWith ex:C .");
        assert_eq!(
            super::super::check_pack_ontology(&unsat, 10_000),
            Err(BoundedCheckRefusal::Inconsistent { witness: ind("A") })
        );

        let abox = ttl("ex:B owl:disjointWith ex:C . ex:y a ex:B, ex:C . ex:x a ex:B .");
        assert_eq!(
            super::super::check_pack_ontology(&abox, 10_000),
            Err(BoundedCheckRefusal::Inconsistent { witness: ind("y") })
        );

        assert_eq!(
            super::super::check_pack_ontology(&clean, 1),
            Err(BoundedCheckRefusal::BudgetExceeded { steps: 1 })
        );
    }

    #[test]
    fn explicit_subclass_preflight_counts_only_forced_distinct_pairs() {
        let mut ttl = String::from("@prefix ex: <http://example.org/> .\n@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n");
        for i in 0..20 {
            ttl.push_str(&format!("ex:C{i} rdfs:subClassOf ex:C{} .\n", i + 1));
        }
        let chain = medulla_rdf::mapping::parse_turtle(&ttl).unwrap();
        assert!(explicit_subclass_pairs_exceed(&chain, 209));
        assert!(!explicit_subclass_pairs_exceed(&chain, 210));
        assert_eq!(
            super::super::check_pack_ontology(&chain, 209),
            Err(BoundedCheckRefusal::BudgetExceeded { steps: 209 })
        );

        let independent = medulla_rdf::mapping::parse_turtle(
            "@prefix ex: <http://example.org/> .\n@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\nex:A rdfs:subClassOf ex:B . ex:C rdfs:subClassOf ex:D .",
        )
        .unwrap();
        assert!(!explicit_subclass_pairs_exceed(&independent, 2));
        assert!(explicit_subclass_pairs_exceed(&independent, 1));
    }

    /// EH-363: `owl:AllDisjointClasses` reaches the tableau (pairwise), and its axiom
    /// node is not an individual.
    // spec: MEDULLA-FEDERATED-QUERY-R012
    #[test]
    fn all_disjoint_classes_constrain_individuals() {
        let parse = |body: &str| {
            parse_dl_ontology(
                &medulla_rdf::mapping::parse_turtle(&format!(
                    "@prefix ex: <http://example.org/> .\n\
                     @prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
                     [] a owl:AllDisjointClasses ; owl:members ( ex:A ex:B ex:C ) .\n{body}"
                ))
                .unwrap(),
            )
        };
        let clash = parse("ex:x a ex:A, ex:C .");
        assert!(!super::super::is_consistent(&clash));
        let fine = parse("ex:x a ex:A . ex:y a ex:C .");
        assert!(super::super::is_consistent(&fine));
        assert!(
            fine.gcis.is_empty() && fine.disjoint_groups.len() == 1,
            "named members form one at-most-one group, not k(k-1)/2 negation GCIs"
        );
        assert_eq!(fine.individuals, BTreeSet::from([ind("x"), ind("y")]));
    }

    /// EH-363: `rdfs:domain`/`rdfs:range` reach the tableau as `∃p.⊤ ⊑ D` / `⊤ ⊑ ∀p.R`
    /// (role-absorbed, through sub-roles), never as `D`/`R` class inclusions.
    #[test]
    fn domain_and_range_constrain_the_ends_of_an_edge() {
        let parse = |body: &str| {
            parse_dl_ontology(
                &medulla_rdf::mapping::parse_turtle(&format!(
                    "@prefix ex: <http://example.org/> .\n\
                     @prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
                     @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
                     ex:memberOf rdfs:domain ex:Thing ; rdfs:range ex:Group .\n\
                     ex:sitsOn rdfs:subPropertyOf ex:memberOf .\n\
                     ex:Thing owl:disjointWith ex:Process .\n\
                     ex:Group owl:disjointWith ex:Process .\n{body}"
                ))
                .unwrap(),
            )
        };
        let source = parse("ex:run a ex:Process . ex:run ex:sitsOn ex:board .");
        assert!(
            !super::super::is_consistent(&source),
            "domain through a sub-role"
        );
        let target = parse("ex:ada ex:memberOf ex:job . ex:job a ex:Process .");
        assert!(!super::super::is_consistent(&target), "range");
        let fine = parse("ex:ada ex:memberOf ex:board . ex:job a ex:Process .");
        assert!(super::super::is_consistent(&fine));
        // Sound: a range does not make every Group-typed class member… nor every
        // individual a Group — only the edge's target.
        assert!(!super::super::is_instance(
            &fine,
            &ind("job"),
            &ind("Group")
        ));
        assert!(super::super::is_instance(
            &fine,
            &ind("board"),
            &ind("Group")
        ));
    }

    /// The budget fails closed with a typed outcome; enough budget decides.
    #[test]
    fn the_search_budget_fails_closed() {
        let mut ont = DlOntology::default();
        for i in 0..20 {
            ont.gcis.push((
                Dl::Or(vec![atom(&format!("P{i}")), atom(&format!("Q{i}"))]),
                atom(&format!("R{i}")),
            ));
            ont.abox_types
                .push((ind(&format!("i{i}")), atom(&format!("P{i}"))));
        }
        let exhausted =
            super::super::is_consistent_within(&ont, DerivationBudget::new(3)).unwrap_err();
        assert_eq!(exhausted, BudgetExhausted { max_steps: 3 });
        assert_eq!(
            super::super::is_consistent_within(&ont, DerivationBudget::new(1_000_000)),
            Ok(true)
        );
    }
}
