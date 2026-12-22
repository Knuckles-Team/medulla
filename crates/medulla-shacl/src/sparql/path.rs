//! SPARQL 1.1 property-path evaluation over the evaluator's active
//! `oxrdf::Graph` (MEDULLA-ORCH-VOCAB-R014.6). Handles every
//! `PropertyPathExpression` form: predicate, `^`, `/`, `|`, `?`, `*`, `+` and
//! negated property sets. Closure walks keep a visited set, so a cyclic graph
//! terminates, and every node expansion draws on a step budget so a shape's
//! query cannot run away on a large graph.

use std::collections::HashSet;

use medulla_rdf::oxrdf::{Graph, NamedNode, NamedOrBlankNodeRef, Term, TermRef};
use spargebra::algebra::PropertyPathExpression;
use spargebra::term::TermPattern;

use super::Solution;

/// Node expansions one path evaluation may spend before it is refused.
pub(super) const PATH_STEP_BUDGET: usize = 1_000_000;

struct Budget(usize);

impl Budget {
    fn spend(&mut self) -> Result<(), String> {
        if self.0 == 0 {
            return Err(format!(
                "property path exceeded its {PATH_STEP_BUDGET}-step budget"
            ));
        }
        self.0 -= 1;
        Ok(())
    }
}

enum End {
    Bound(Term),
    Var(String),
}

fn resolve(pattern: &TermPattern, init: &Solution) -> End {
    let name = match pattern {
        TermPattern::Variable(variable) => variable.as_str().to_string(),
        TermPattern::BlankNode(blank) => format!("__bnode_{}", blank.as_str()),
        TermPattern::NamedNode(node) => return End::Bound(Term::NamedNode(node.clone())),
        TermPattern::Literal(literal) => return End::Bound(Term::Literal(literal.clone())),
        #[allow(unreachable_patterns)]
        _ => return End::Var(String::new()),
    };
    match init.get(&name) {
        Some(term) => End::Bound(term.clone()),
        None => End::Var(name),
    }
}

/// Every node `path` reaches from `from`, each once.
pub(super) fn values_from(
    graph: &Graph,
    path: &PropertyPathExpression,
    from: &Term,
) -> Result<Vec<Term>, String> {
    reach(graph, path, from, true, &mut Budget(PATH_STEP_BUDGET))
}

/// Every `(subject, object)` solution of `subject path object`, extending `init`.
pub(super) fn eval_path(
    graph: &Graph,
    subject: &TermPattern,
    path: &PropertyPathExpression,
    object: &TermPattern,
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    let mut budget = Budget(PATH_STEP_BUDGET);
    let subject_end = resolve(subject, init);
    let object_end = resolve(object, init);
    let pairs: Vec<(Term, Term)> = match (&subject_end, &object_end) {
        (End::Bound(from), _) => reach(graph, path, from, true, &mut budget)?
            .into_iter()
            .map(|to| (from.clone(), to))
            .collect(),
        (End::Var(_), End::Bound(to)) => reach(graph, path, to, false, &mut budget)?
            .into_iter()
            .map(|from| (from, to.clone()))
            .collect(),
        (End::Var(_), End::Var(_)) => {
            let mut pairs = Vec::new();
            for from in all_nodes(graph) {
                for to in reach(graph, path, &from, true, &mut budget)? {
                    pairs.push((from.clone(), to));
                }
            }
            pairs
        }
    };
    let mut output = Vec::new();
    for (from, to) in pairs {
        let mut solution = init.clone();
        if bind(&subject_end, &from, &mut solution) && bind(&object_end, &to, &mut solution) {
            output.push(solution);
        }
    }
    Ok(output)
}

fn bind(end: &End, value: &Term, solution: &mut Solution) -> bool {
    match end {
        End::Bound(expected) => expected == value,
        End::Var(name) => match solution.get(name) {
            Some(existing) => existing == value,
            None => {
                solution.insert(name.clone(), value.clone());
                true
            }
        },
    }
}

fn all_nodes(graph: &Graph) -> Vec<Term> {
    let mut seen: HashSet<Term> = HashSet::new();
    let mut nodes = Vec::new();
    for triple in graph.iter() {
        let subject = match triple.subject {
            NamedOrBlankNodeRef::NamedNode(node) => Term::NamedNode(node.into_owned()),
            NamedOrBlankNodeRef::BlankNode(blank) => Term::BlankNode(blank.into_owned()),
        };
        for node in [subject, triple.object.into_owned()] {
            if seen.insert(node.clone()) {
                nodes.push(node);
            }
        }
    }
    nodes
}

/// Nodes reachable from `from` over `path` (forward) or that reach `from` (backward).
fn reach(
    graph: &Graph,
    path: &PropertyPathExpression,
    from: &Term,
    forward: bool,
    budget: &mut Budget,
) -> Result<Vec<Term>, String> {
    budget.spend()?;
    let mut out: Vec<Term> = Vec::new();
    let push = |term: Term, out: &mut Vec<Term>| {
        if !out.contains(&term) {
            out.push(term);
        }
    };
    match path {
        PropertyPathExpression::NamedNode(predicate) => {
            for term in edges(graph, from, forward, |p| p == predicate) {
                push(term, &mut out);
            }
        }
        PropertyPathExpression::NegatedPropertySet(names) => {
            for term in edges(graph, from, forward, |p| !names.contains(p)) {
                push(term, &mut out);
            }
        }
        PropertyPathExpression::Reverse(inner) => {
            for term in reach(graph, inner, from, !forward, budget)? {
                push(term, &mut out);
            }
        }
        PropertyPathExpression::Sequence(first, second) => {
            let (head, tail) = if forward {
                (first, second)
            } else {
                (second, first)
            };
            for middle in reach(graph, head, from, forward, budget)? {
                for term in reach(graph, tail, &middle, forward, budget)? {
                    push(term, &mut out);
                }
            }
        }
        PropertyPathExpression::Alternative(left, right) => {
            for branch in [left, right] {
                for term in reach(graph, branch, from, forward, budget)? {
                    push(term, &mut out);
                }
            }
        }
        PropertyPathExpression::ZeroOrOne(inner) => {
            push(from.clone(), &mut out);
            for term in reach(graph, inner, from, forward, budget)? {
                push(term, &mut out);
            }
        }
        PropertyPathExpression::ZeroOrMore(inner) => {
            out = closure(graph, inner, from, forward, true, budget)?;
        }
        PropertyPathExpression::OneOrMore(inner) => {
            out = closure(graph, inner, from, forward, false, budget)?;
        }
    }
    Ok(out)
}

/// Transitive closure of one step; `include_start` adds the zero-length match.
fn closure(
    graph: &Graph,
    step: &PropertyPathExpression,
    from: &Term,
    forward: bool,
    include_start: bool,
    budget: &mut Budget,
) -> Result<Vec<Term>, String> {
    let mut visited: HashSet<Term> = HashSet::new();
    let mut order: Vec<Term> = Vec::new();
    if include_start {
        visited.insert(from.clone());
        order.push(from.clone());
    }
    let mut frontier = vec![from.clone()];
    while let Some(node) = frontier.pop() {
        for next in reach(graph, step, &node, forward, budget)? {
            if visited.insert(next.clone()) {
                order.push(next.clone());
                frontier.push(next);
            }
        }
    }
    Ok(order)
}

fn edges(
    graph: &Graph,
    from: &Term,
    forward: bool,
    predicate_ok: impl Fn(&NamedNode) -> bool,
) -> Vec<Term> {
    let mut out = Vec::new();
    if forward {
        let subject = match from {
            Term::NamedNode(node) => NamedOrBlankNodeRef::NamedNode(node.as_ref()),
            Term::BlankNode(blank) => NamedOrBlankNodeRef::BlankNode(blank.as_ref()),
            _ => return out,
        };
        for triple in graph.triples_for_subject(subject) {
            if predicate_ok(&triple.predicate.into_owned()) {
                out.push(triple.object.into_owned());
            }
        }
    } else {
        let object: TermRef<'_> = from.as_ref();
        for triple in graph.triples_for_object(object) {
            if predicate_ok(&triple.predicate.into_owned()) {
                out.push(match triple.subject {
                    NamedOrBlankNodeRef::NamedNode(node) => Term::NamedNode(node.into_owned()),
                    NamedOrBlankNodeRef::BlankNode(blank) => Term::BlankNode(blank.into_owned()),
                });
            }
        }
    }
    out
}
