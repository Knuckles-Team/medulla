//! The shapes of a policy, parsed once (MEDULLA-DURABLE-KERNEL-R064).
//!
//! [`crate::validate`] parses every shape from its graph at each call. A write guard asks the
//! same shapes at every write, so [`CompiledPolicy`] holds them parsed, each with the triples
//! that decide it ([`crate::reads`]) and the distance it reads from a written node
//! ([`crate::radius`]). Both forms run the same validator and give the same report.

use std::collections::{HashMap, HashSet};

use medulla_rdf::oxrdf::{Graph, NamedNode, NamedNodeRef, NamedOrBlankNode, Term, Triple};

use crate::icv::{introduced_violations, IcvViolation};
use crate::radius::{reads_forward, shape_radius, FocusRadius};
use crate::reads::{shape_reads, shape_steps, Reads};
use crate::report::ValidationReport;
use crate::shapes::{Constraint, Path, Shape, ShapesGraph, SparqlConstraint, Target};
use crate::validate::Validator;
use crate::vocab::{self, RDF_TYPE};

/// Every shape and SPARQL constraint a shapes graph's roots reach, by node.
#[derive(Debug, Default)]
pub(crate) struct ParsedShapes {
    pub(crate) shapes: HashMap<Term, Shape>,
    pub(crate) sparql: HashMap<Term, SparqlConstraint>,
}

impl ParsedShapes {
    /// Whether the evaluation of the shape `id`, with every shape it refers to, can fail: it has
    /// a SPARQL constraint, or a path that is a walk or is not well formed.
    fn can_fail(&self, id: &Term, seen: &mut HashSet<Term>) -> bool {
        if !seen.insert(id.clone()) {
            return false;
        }
        let Some(shape) = self.shapes.get(id) else {
            return true;
        };
        matches!(shape.path, Some(Path::Expression(_) | Path::Malformed(_)))
            || shape.constraints.iter().any(|constraint| match constraint {
                Constraint::Sparql(_) => true,
                Constraint::Node(inner) | Constraint::Not(inner) | Constraint::Property(inner) => {
                    self.can_fail(inner, seen)
                }
                Constraint::And(inner) | Constraint::Or(inner) | Constraint::Xone(inner) => {
                    inner.iter().any(|inner| self.can_fail(inner, seen))
                }
                _ => false,
            })
    }

    fn collect(&mut self, graph: &ShapesGraph<'_>, id: &Term) {
        if self.shapes.contains_key(id) {
            return;
        }
        let shape = graph.parse_shape(id);
        self.shapes.insert(id.clone(), shape.clone());
        for constraint in &shape.constraints {
            match constraint {
                Constraint::Node(inner) | Constraint::Not(inner) | Constraint::Property(inner) => {
                    self.collect(graph, inner);
                }
                Constraint::And(inner) | Constraint::Or(inner) | Constraint::Xone(inner) => {
                    for id in inner {
                        self.collect(graph, id);
                    }
                }
                Constraint::Sparql(id) => {
                    if let Some(query) = graph.parse_sparql_constraint(id) {
                        self.sparql.insert(id.clone(), query);
                    }
                }
                _ => {}
            }
        }
    }
}

/// An active root shape with what a write must touch, and how far it then reads.
#[derive(Debug)]
struct Root {
    id: Term,
    reads: Reads,
    /// The part of `reads` its constraints read ([`shape_steps`]).
    steps: Reads,
    radius: FocusRadius,
    /// Whether it reads along outgoing edges alone ([`reads_forward`]).
    forward: bool,
    /// The classes whose instances are its focus nodes; `None` when it finds some otherwise.
    classes: Option<Vec<NamedNode>>,
    /// Whether its evaluation can fail on some data ([`ParsedShapes::can_fail`]).
    can_fail: bool,
}

impl Root {
    fn of(id: Term, graph: &Graph, held: &ShapesGraph<'_>, parsed: &ParsedShapes) -> Self {
        let shape = held.shape(&id);
        let class = |target: &Target| match target {
            Target::Class(class) => Some(class.clone()),
            _ => None,
        };
        Root {
            reads: shape_reads(held, &shape),
            steps: shape_steps(held, &shape),
            radius: subject(&id).map_or(FocusRadius::Unbounded, |node| shape_radius(graph, &node)),
            forward: subject(&id).is_some_and(|node| reads_forward(graph, &node)),
            classes: shape.targets.iter().map(class).collect(),
            can_fail: parsed.can_fail(&id, &mut HashSet::new()),
            id,
        }
    }

    /// Whether the shape can have a focus node before or after a change of `triples` to a graph
    /// that has an instance of the classes `held` tells.
    fn can_have_focus<'t>(
        &self,
        mut triples: impl Iterator<Item = &'t Triple>,
        held: impl Fn(&NamedNode) -> bool,
    ) -> bool {
        let Some(classes) = &self.classes else {
            return true;
        };
        classes.iter().any(held)
            || triples.any(|triple| {
                triple.predicate.as_str() == RDF_TYPE
                    && matches!(&triple.object, Term::NamedNode(class) if classes.contains(class))
            })
    }
}

/// The root shapes one change is checked against, and how much of the graph they read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyScope {
    roots: Vec<usize>,
    radius: FocusRadius,
}

/// How one root shape of a scope finds what decides its results (MEDULLA-TYPED-PACKS-R051.6).
#[derive(Debug, Clone, Copy)]
pub struct ShapeWalk<'p> {
    /// The triples its results depend on: a walk starts at those of the change.
    pub reads: &'p Reads,
    /// The triples its constraints read: a walk goes on over no other predicate.
    pub steps: &'p Reads,
    /// How far it reaches.
    pub radius: FocusRadius,
    /// Whether it reads its focus nodes along outgoing edges alone, so a change is decided by the
    /// nodes that lead to a subject of it and what those lead to.
    pub forward: bool,
}

impl PolicyScope {
    /// Whether no shape of the policy can be violated by the change.
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    /// How many root shapes the change is checked against.
    pub fn root_count(&self) -> usize {
        self.roots.len()
    }

    /// The neighbourhood of the change the shapes read.
    pub fn radius(&self) -> FocusRadius {
        self.radius
    }
}

/// A shapes graph whose active root shapes are parsed once and reused across writes.
#[derive(Debug)]
pub struct CompiledPolicy {
    graph: Graph,
    parsed: ParsedShapes,
    roots: Vec<Root>,
}

impl CompiledPolicy {
    /// Parse every shape of `graph` that a root shape reaches.
    pub fn compile(graph: Graph) -> Self {
        let plain = ShapesGraph::new(&graph);
        let mut parsed = ParsedShapes::default();
        let ids = plain.root_shapes();
        for id in &ids {
            parsed.collect(&plain, id);
        }
        let held = ShapesGraph::compiled(&graph, &parsed);
        let roots = ids
            .into_iter()
            .filter(|id| !held.shape(id).deactivated)
            .map(|id| Root::of(id, &graph, &held, &parsed))
            .collect();
        CompiledPolicy {
            graph,
            parsed,
            roots,
        }
    }

    /// Refuse shapes that select their nodes with `sh:target`: no query or custom target is
    /// evaluated, so such a shape would accept everything without a word.
    pub fn require_applied_targets(&self) -> Result<(), String> {
        let shapes = ShapesGraph::new(&self.graph);
        let unapplied = self
            .graph
            .triples_for_predicate(NamedNodeRef::new_unchecked(vocab::TARGET))
            .map(|triple| Term::from(triple.subject.into_owned()))
            .filter(|shape| !shapes.parse_shape(shape).deactivated)
            .map(|shape| shapes.shape_name(&shape))
            .min();
        match unapplied {
            Some(shape) => Err(format!(
                "the shape {shape} selects its nodes with sh:target, which is not evaluated; use \
                 sh:targetClass, sh:targetNode, sh:targetSubjectsOf or sh:targetObjectsOf"
            )),
            None => Ok(()),
        }
    }

    /// The shapes graph this policy was compiled from.
    pub fn graph(&self) -> &Graph {
        &self.graph
    }

    /// Number of active root shapes held.
    pub fn root_count(&self) -> usize {
        self.roots.len()
    }

    pub(crate) fn shapes(&self) -> ShapesGraph<'_> {
        ShapesGraph::compiled(&self.graph, &self.parsed)
    }

    pub(crate) fn root_shapes(&self) -> impl Iterator<Item = &Shape> {
        self.roots
            .iter()
            .filter_map(|root| self.parsed.shapes.get(&root.id))
    }

    /// The root shapes every write is checked against, because what they read cannot be named.
    pub fn always_checked(&self) -> Vec<String> {
        self.roots
            .iter()
            .filter(|root| root.reads.is_anything())
            .map(|root| root.id.to_string())
            .collect()
    }

    /// Every root shape, whatever the change.
    pub fn whole(&self) -> PolicyScope {
        self.scope_of(|_| true)
    }

    /// The root shapes a change of `triples` can violate: the ones that can match a triple of it
    /// and can have a focus node. `held` tells whether the graph can have an instance of a class;
    /// a shape that targets only classes without one checks nothing.
    pub fn scope<'t>(
        &self,
        triples: impl Iterator<Item = &'t Triple>,
        held: impl Fn(&NamedNode) -> bool,
    ) -> PolicyScope {
        // A shape tells triples apart by their predicate and, for `rdf:type`, their class.
        let mut kinds = HashSet::new();
        let kinds: Vec<&Triple> = triples
            .filter(|triple| {
                let class = (triple.predicate.as_str() == RDF_TYPE).then_some(&triple.object);
                kinds.insert((&triple.predicate, class))
            })
            .collect();
        self.scope_of(|root| {
            (root.reads.is_anything() || kinds.iter().any(|triple| root.reads.matches(triple)))
                && root.can_have_focus(kinds.iter().copied(), &held)
        })
    }

    fn scope_of(&self, selects: impl Fn(&Root) -> bool) -> PolicyScope {
        let mut widest = 0;
        let mut bounded = true;
        let mut roots = Vec::new();
        for (index, root) in self.roots.iter().enumerate() {
            if !selects(root) {
                continue;
            }
            roots.push(index);
            match root.radius {
                FocusRadius::Bounded(hops) => widest = widest.max(hops),
                FocusRadius::Unbounded => bounded = false,
            }
        }
        PolicyScope {
            roots,
            radius: if bounded {
                FocusRadius::Bounded(widest)
            } else {
                FocusRadius::Unbounded
            },
        }
    }

    /// The walk of every root shape of `scope`.
    pub fn walks(&self, scope: &PolicyScope) -> impl Iterator<Item = ShapeWalk<'_>> {
        let roots = scope.roots.clone();
        roots
            .into_iter()
            .filter_map(|index| self.roots.get(index))
            .map(|root| ShapeWalk {
                reads: &root.reads,
                steps: &root.steps,
                radius: root.radius,
                forward: root.forward,
            })
    }

    /// The active root shapes that cannot be evaluated over `data_graph`, each with the cause.
    /// Only a SPARQL constraint or a path of several steps can fail, so the others are not run.
    pub fn unevaluable(&self, data_graph: &Graph) -> Vec<(String, String)> {
        self.roots
            .iter()
            .enumerate()
            .filter(|(_, root)| root.can_fail)
            .filter_map(|(index, root)| {
                let scope = PolicyScope {
                    roots: vec![index],
                    radius: root.radius,
                };
                let cause = self.validate_scope(&scope, data_graph).err()?;
                Some((root.id.to_string(), cause))
            })
            .collect()
    }

    /// Whether [`Self::unevaluable`] has a shape to run.
    pub fn can_fail(&self) -> bool {
        self.roots.iter().any(|root| root.can_fail)
    }

    /// Validate `data_graph` against every root shape. `Err` as for [`crate::validate`].
    pub fn validate(&self, data_graph: &Graph) -> Result<ValidationReport, String> {
        self.validate_scope(&self.whole(), data_graph)
    }

    pub(crate) fn validate_scope(
        &self,
        scope: &PolicyScope,
        data_graph: &Graph,
    ) -> Result<ValidationReport, String> {
        let validator = Validator::new(self.shapes(), data_graph);
        let mut results = Vec::new();
        for root in scope
            .roots
            .iter()
            .filter_map(|index| self.roots.get(*index))
        {
            validator
                .validate_root(&validator.shape(&root.id), &mut results)
                .map_err(|error| format!("shape {}: {error}", root.id))?;
        }
        Ok(ValidationReport::from_results(results))
    }

    /// The violations of the shapes of `scope` that the change introduces into `base`, read over
    /// the entailed post-state as [`crate::check_write_with_inferences`] reads it.
    pub fn introduced(
        &self,
        scope: &PolicyScope,
        base: &Graph,
        additions: &[Triple],
        removals: &[Triple],
        inferred: &[Triple],
    ) -> Result<Vec<IcvViolation>, String> {
        introduced_violations(self, scope, base, additions, removals, inferred)
    }
}

fn subject(id: &Term) -> Option<NamedOrBlankNode> {
    match id {
        Term::NamedNode(node) => Some(node.clone().into()),
        Term::BlankNode(node) => Some(node.clone().into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes::parse_count;

    /// MEDULLA-DURABLE-KERNEL-R064: a compiled policy never parses a shape again, whether the
    /// write is accepted or refused with its witness.
    #[test]
    fn a_write_checked_by_a_compiled_policy_parses_no_shape() {
        let shapes = crate::graph_from_turtle(
            "@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <http://example.org/> . \
             ex:S a sh:NodeShape ; sh:targetClass ex:T ; sh:node ex:Named ; \
               sh:property [ sh:path ex:p ; sh:maxCount 1 ] . \
             ex:Named a sh:NodeShape ; sh:property [ sh:path ex:name ; sh:minCount 1 ] .",
        )
        .unwrap();
        let policy = CompiledPolicy::compile(shapes);
        let base = crate::graph_from_turtle(
            "@prefix ex: <http://example.org/> . ex:a a ex:T ; ex:name \"a\" ; ex:p ex:b .",
        )
        .unwrap();
        let write = |object: &str| {
            let graph = crate::graph_from_turtle(&format!(
                "@prefix ex: <http://example.org/> . ex:a ex:p {object} ."
            ))
            .unwrap();
            graph.iter().map(|t| t.into_owned()).collect::<Vec<_>>()
        };
        let before = parse_count();
        for (object, violations) in [("ex:b", 0), ("ex:c", 1)] {
            let additions = write(object);
            let scope = policy.scope(additions.iter(), |_| true);
            let introduced = policy
                .introduced(&scope, &base, &additions, &[], &[])
                .unwrap();
            assert_eq!(introduced.len(), violations);
        }
        assert_eq!(parse_count(), before);
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R794.4
    /// A shape that no evaluation would ever reach is named, unless its author switched it off.
    #[test]
    fn a_shape_with_a_query_target_is_refused_by_name() {
        let check = |shape: &str| {
            let shapes = crate::graph_from_turtle(&format!(
                "@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <http://example.org/> . \
                 ex:S a sh:NodeShape ; sh:property [ sh:path ex:p ; sh:maxCount 1 ] ; {shape} ."
            ))
            .unwrap();
            CompiledPolicy::compile(shapes).require_applied_targets()
        };
        let query =
            "sh:target [ a sh:SPARQLTarget ; sh:select \"SELECT ?this WHERE { ?this a ?c }\" ]";
        for shape in [
            query,
            "sh:target ex:Custom",
            &format!("sh:targetClass ex:T ; {query}"),
        ] {
            let refused = check(shape).expect_err(shape);
            assert!(refused.contains("<http://example.org/S>"), "{refused}");
            assert!(refused.contains("sh:target,"), "{refused}");
        }
        assert_eq!(check("sh:targetClass ex:T"), Ok(()));
        assert_eq!(check(&format!("{query} ; sh:deactivated true")), Ok(()));
    }
}
