//! Which triples decide whether a shape holds (MEDULLA-DURABLE-KERNEL-R064.2).
//!
//! A shape finds its focus nodes through its targets and reads their data through its paths,
//! its `sh:class` constraints and its SPARQL constraints. A write that neither adds nor removes
//! a triple one of these can match leaves every result of the shape as it was, so it cannot
//! introduce a violation of it, however far the shape reaches.

use std::collections::HashSet;

use medulla_rdf::oxrdf::{NamedNode, Term, Triple};

use crate::shapes::{Constraint, Path, Shape, ShapesGraph, Target};
use crate::sparql::reads::{path_reads, select_reads};
use crate::vocab::RDF_TYPE;

/// The triples a shape or a query can match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reads {
    anything: bool,
    predicates: HashSet<NamedNode>,
    /// The classes of the `rdf:type` triples it can match, when it names them.
    classes: HashSet<NamedNode>,
}

impl Reads {
    /// Every triple.
    pub fn anything() -> Self {
        Reads {
            anything: true,
            ..Self::default()
        }
    }

    pub(crate) fn all(&mut self) {
        self.anything = true;
    }

    pub(crate) fn predicate(&mut self, predicate: NamedNode) {
        self.predicates.insert(predicate);
    }

    pub(crate) fn class(&mut self, class: NamedNode) {
        self.classes.insert(class);
    }

    fn join(&mut self, other: Reads) {
        self.anything |= other.anything;
        self.predicates.extend(other.predicates);
        self.classes.extend(other.classes);
    }

    /// Whether every triple is read.
    pub fn is_anything(&self) -> bool {
        self.anything
    }

    /// Whether a step can go on over a triple with `predicate`. A test for a class ends at the
    /// type triple of the node, so it takes no step over `rdf:type`.
    pub fn follows(&self, predicate: &str) -> bool {
        self.anything || self.predicates.iter().any(|one| one.as_str() == predicate)
    }

    /// Whether `triple` can be matched.
    pub fn matches(&self, triple: &Triple) -> bool {
        self.anything
            || self.predicates.contains(&triple.predicate)
            || (triple.predicate.as_str() == RDF_TYPE
                && matches!(&triple.object, Term::NamedNode(class) if self.classes.contains(class)))
    }
}

/// The triples that decide the results of `root`, with every shape it refers to.
pub(crate) fn shape_reads(shapes: &ShapesGraph<'_>, root: &Shape) -> Reads {
    let mut reads = Reads::default();
    for target in &root.targets {
        match target {
            Target::Class(class) => reads.class(class.clone()),
            Target::SubjectsOf(predicate) | Target::ObjectsOf(predicate) => {
                reads.predicate(predicate.clone());
            }
            Target::Node(_) => {}
        }
    }
    reads.join(shape_steps(shapes, root));
    reads
}

/// The triples the constraints of `root` read, with every shape it refers to. A triple that only
/// makes a node a target decides that node alone, so nothing is reached over it.
pub(crate) fn shape_steps(shapes: &ShapesGraph<'_>, root: &Shape) -> Reads {
    let mut reads = Reads::default();
    constraint_reads(shapes, root, &mut reads, &mut HashSet::new());
    reads
}

fn constraint_reads(
    shapes: &ShapesGraph<'_>,
    shape: &Shape,
    reads: &mut Reads,
    seen: &mut HashSet<Term>,
) {
    if !seen.insert(shape.id.clone()) {
        return;
    }
    match &shape.path {
        None => {}
        Some(Path::Predicate(predicate)) => reads.predicate(predicate.clone()),
        Some(Path::Expression(path)) => path_reads(path, reads),
        Some(Path::Malformed(_)) => reads.all(),
    }
    // Every predicate of a value node is compared with the allowed ones.
    if shape.closed {
        reads.all();
    }
    for constraint in &shape.constraints {
        match constraint {
            Constraint::Class(class) => reads.class(class.clone()),
            Constraint::Sparql(id) => reads.join(
                shapes
                    .sparql_constraint(id)
                    .map_or_else(Reads::anything, |query| {
                        select_reads(&query.select, &query.prefixes)
                    }),
            ),
            Constraint::Node(id) | Constraint::Not(id) | Constraint::Property(id) => {
                constraint_reads(shapes, &shapes.shape(id), reads, seen);
            }
            Constraint::And(ids) | Constraint::Or(ids) | Constraint::Xone(ids) => {
                for id in ids {
                    constraint_reads(shapes, &shapes.shape(id), reads, seen);
                }
            }
            // Decided by the value nodes alone.
            Constraint::MinCount(_)
            | Constraint::MaxCount(_)
            | Constraint::Datatype(_)
            | Constraint::NodeKind(_)
            | Constraint::Range(_, _)
            | Constraint::MinLength(_)
            | Constraint::MaxLength(_)
            | Constraint::Pattern { .. }
            | Constraint::LanguageIn(_)
            | Constraint::In(_)
            | Constraint::HasValue(_) => {}
        }
    }
}
