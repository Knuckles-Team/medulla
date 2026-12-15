//! How far from a written node a write can change a shape's verdict.
//!
//! A write that names some nodes can newly violate a constraint only on a node whose
//! shape paths reach a written triple, and deciding that node reads the triples its paths
//! walk. Reading the graph around the written nodes is therefore sound exactly when it
//! reaches that far; the reach is a property of the policy's shapes, so it is computed from
//! them (MEDULLA-TYPED-PACKS-R051.2, MEDULLA-INGEST-WORKER-R921.3).
//!
//! Path depth: an IRI or inverse step is one hop, a sequence adds its steps, an
//! alternative takes its widest branch. A `zeroOrMore` or `oneOrMore` path, a SPARQL-based
//! constraint, or a cycle of shape references has no bound, and the policy then keeps the
//! full-graph check.

use std::collections::BTreeSet;

use medulla_rdf::oxrdf::{Graph, NamedNode, NamedOrBlankNode, Term};

use crate::vocab::{RDF_FIRST, RDF_NIL, RDF_REST, SH};

/// The neighbourhood a write must read for a policy's verdict to be exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusRadius {
    /// Every node within this many hops (either direction) of a written node.
    Bounded(usize),
    /// The policy reaches without bound: read the whole graph.
    Unbounded,
}

fn sh(local: &str) -> NamedNode {
    NamedNode::new_unchecked(format!("{SH}{local}"))
}

fn objects(shapes: &Graph, subject: &NamedOrBlankNode, predicate: &NamedNode) -> Vec<Term> {
    shapes
        .objects_for_subject_predicate(subject, predicate)
        .map(|term| term.into_owned())
        .collect()
}

fn as_subject(term: &Term) -> Option<NamedOrBlankNode> {
    match term {
        Term::NamedNode(node) => Some(NamedOrBlankNode::NamedNode(node.clone())),
        Term::BlankNode(node) => Some(NamedOrBlankNode::BlankNode(node.clone())),
        _ => None,
    }
}

/// The members of the RDF list headed by `head`; `None` when it is not a well-formed list.
fn list_members(shapes: &Graph, head: &NamedOrBlankNode) -> Option<Vec<Term>> {
    let first = NamedNode::new_unchecked(RDF_FIRST);
    let rest = NamedNode::new_unchecked(RDF_REST);
    let mut members = Vec::new();
    let mut cursor = head.clone();
    let mut seen = BTreeSet::new();
    loop {
        if matches!(&cursor, NamedOrBlankNode::NamedNode(node) if node.as_str() == RDF_NIL) {
            return Some(members);
        }
        if !seen.insert(cursor.to_string()) {
            return None;
        }
        members.push(objects(shapes, &cursor, &first).into_iter().next()?);
        cursor = as_subject(&objects(shapes, &cursor, &rest).into_iter().next()?)?;
    }
}

/// The hops a property path walks; `None` when it has no bound.
fn path_depth(shapes: &Graph, path: &Term) -> Option<usize> {
    let Term::BlankNode(_) = path else {
        return Some(1);
    };
    let node = as_subject(path)?;
    for unbounded in ["zeroOrMorePath", "oneOrMorePath"] {
        if !objects(shapes, &node, &sh(unbounded)).is_empty() {
            return None;
        }
    }
    for wrapper in ["inversePath", "zeroOrOnePath"] {
        if let Some(inner) = objects(shapes, &node, &sh(wrapper)).first() {
            return path_depth(shapes, inner);
        }
    }
    if let Some(alternatives) = objects(shapes, &node, &sh("alternativePath")).first() {
        let members = list_members(shapes, &as_subject(alternatives)?)?;
        let mut widest = 0;
        for member in &members {
            widest = widest.max(path_depth(shapes, member)?);
        }
        return Some(widest);
    }
    // A sequence: the blank node is itself the list.
    let members = list_members(shapes, &node)?;
    let mut total = 0usize;
    for member in &members {
        total = total.checked_add(path_depth(shapes, member)?)?;
    }
    Some(total)
}

/// The hops a shape reaches from its focus node; `None` when it has no bound.
fn shape_depth(
    shapes: &Graph,
    shape: &NamedOrBlankNode,
    visiting: &mut BTreeSet<String>,
) -> Option<usize> {
    if !visiting.insert(shape.to_string()) {
        return None;
    }
    let reach = shape_reach(shapes, shape, visiting);
    visiting.remove(&shape.to_string());
    reach
}

fn shape_reach(
    shapes: &Graph,
    shape: &NamedOrBlankNode,
    visiting: &mut BTreeSet<String>,
) -> Option<usize> {
    for sparql in ["sparql", "select", "ask", "SPARQLConstraint"] {
        if !objects(shapes, shape, &sh(sparql)).is_empty() {
            return None;
        }
    }
    // The path this shape walks from its focus node, then whatever is checked at the
    // end of it: nested property shapes and shapes applied to the value nodes.
    let own = match objects(shapes, shape, &sh("path")).first() {
        Some(path) => path_depth(shapes, path)?,
        None => 0,
    };
    let mut inner = 0usize;
    for property in objects(shapes, shape, &sh("property")) {
        inner = inner.max(shape_depth(shapes, &as_subject(&property)?, visiting)?);
    }
    for combinator in ["node", "not", "qualifiedValueShape"] {
        for target in objects(shapes, shape, &sh(combinator)) {
            inner = inner.max(shape_depth(shapes, &as_subject(&target)?, visiting)?);
        }
    }
    for combinator in ["and", "or", "xone"] {
        for list in objects(shapes, shape, &sh(combinator)) {
            for member in list_members(shapes, &as_subject(&list)?)? {
                inner = inner.max(shape_depth(shapes, &as_subject(&member)?, visiting)?);
            }
        }
    }
    let mut depth = own.checked_add(inner)?;
    for comparison in ["equals", "disjoint", "lessThan", "lessThanOrEquals"] {
        if !objects(shapes, shape, &sh(comparison)).is_empty() {
            depth = depth.max(1);
        }
    }
    Some(depth)
}

/// The focus radius of a shapes graph: the widest reach of any of its shapes.
///
/// A constraint that reads a value node's own data (class, node, datatype of what a path
/// reaches) adds one hop to the path, and the triples a path walks from a focus node that is
/// itself `depth - 1` hops from the write add that much again, so the radius is
/// `2 * (reach + 1) - 1`.
pub fn focus_radius(shapes: &Graph) -> FocusRadius {
    let mut subjects: BTreeSet<String> = BTreeSet::new();
    let mut widest = 0usize;
    for triple in shapes.iter() {
        if !triple.predicate.as_str().starts_with(SH) {
            continue;
        }
        let subject = triple.subject.into_owned();
        if !subjects.insert(subject.to_string()) {
            continue;
        }
        match shape_depth(shapes, &subject, &mut BTreeSet::new()) {
            Some(reach) => widest = widest.max(reach),
            None => return FocusRadius::Unbounded,
        }
    }
    FocusRadius::Bounded(2 * (widest + 1) - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::graph_from_turtle;

    fn radius(body: &str) -> FocusRadius {
        let shapes = graph_from_turtle(&format!(
            "@prefix sh: <http://www.w3.org/ns/shacl#> .\n@prefix ex: <http://example.org/> .\n{body}"
        ))
        .unwrap();
        focus_radius(&shapes)
    }

    #[test]
    fn a_direct_path_reaches_one_hop() {
        let one = radius("ex:S a sh:NodeShape ; sh:targetClass ex:P ; sh:property [ sh:path ex:m ; sh:maxCount 1 ] .");
        assert_eq!(one, FocusRadius::Bounded(3));
    }

    #[test]
    fn a_sequence_adds_and_an_alternative_takes_the_widest() {
        let sequence = radius("ex:S a sh:NodeShape ; sh:property [ sh:path ( ex:a ex:b ) ; sh:minCount 1 ] .");
        let alternative = radius("ex:S a sh:NodeShape ; sh:property [ sh:path [ sh:alternativePath ( ex:a ( ex:b ex:c ) ) ] ; sh:minCount 1 ] .");
        assert_eq!(sequence, FocusRadius::Bounded(5));
        assert_eq!(alternative, FocusRadius::Bounded(5));
    }

    #[test]
    fn an_inverse_step_counts() {
        let inverse = radius("ex:S a sh:NodeShape ; sh:property [ sh:path ( [ sh:inversePath ex:a ] ex:b ) ; sh:minCount 1 ] .");
        assert_eq!(inverse, FocusRadius::Bounded(5));
    }

    #[test]
    fn an_unbounded_path_or_a_sparql_constraint_has_no_radius() {
        assert_eq!(
            radius("ex:S a sh:NodeShape ; sh:property [ sh:path [ sh:oneOrMorePath ex:a ] ; sh:minCount 1 ] ."),
            FocusRadius::Unbounded
        );
        assert_eq!(
            radius("ex:S a sh:NodeShape ; sh:sparql [ sh:select \"SELECT $this WHERE { $this ?p ?o }\" ] ."),
            FocusRadius::Unbounded
        );
    }
}
