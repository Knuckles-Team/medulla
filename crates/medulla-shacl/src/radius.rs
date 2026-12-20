//! How far from a written node a write can change a shape's verdict.
//!
//! A write that names some nodes can newly violate a constraint only on a node whose
//! shape paths reach a written triple, and deciding that node reads the triples its paths
//! walk. Reading the graph around the written nodes is therefore sound exactly when it
//! reaches that far; the reach is a property of the policy's shapes, so it is computed from
//! them (MEDULLA-TYPED-PACKS-R051.2, MEDULLA-INGEST-WORKER-R921.3).
//!
//! Path depth: an IRI or inverse step is one hop, a sequence adds its steps, an
//! alternative takes its widest branch. A SPARQL target adds the reach of its query. A
//! `zeroOrMore` or `oneOrMore` path, a SPARQL query that cannot be walked, or a cycle of
//! shape references has no bound, and the policy then keeps the full-graph check.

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

type Reach = Result<usize, &'static str>;

const MALFORMED: &str = "a malformed path or shape reference";

/// The members of the RDF list headed by `head`.
fn list_members(shapes: &Graph, head: &NamedOrBlankNode) -> Result<Vec<Term>, &'static str> {
    let first = NamedNode::new_unchecked(RDF_FIRST);
    let rest = NamedNode::new_unchecked(RDF_REST);
    let mut members = Vec::new();
    let mut cursor = head.clone();
    let mut seen = BTreeSet::new();
    loop {
        if matches!(&cursor, NamedOrBlankNode::NamedNode(node) if node.as_str() == RDF_NIL) {
            return Ok(members);
        }
        if !seen.insert(cursor.to_string()) {
            return Err(MALFORMED);
        }
        members.push(
            objects(shapes, &cursor, &first)
                .into_iter()
                .next()
                .ok_or(MALFORMED)?,
        );
        let next = objects(shapes, &cursor, &rest)
            .into_iter()
            .next()
            .ok_or(MALFORMED)?;
        cursor = as_subject(&next).ok_or(MALFORMED)?;
    }
}

fn subject_of(term: &Term) -> Result<NamedOrBlankNode, &'static str> {
    as_subject(term).ok_or(MALFORMED)
}

/// The hops a property path walks; `Err` names why it has no bound.
fn path_depth(shapes: &Graph, path: &Term) -> Reach {
    let Term::BlankNode(_) = path else {
        return Ok(1);
    };
    let node = subject_of(path)?;
    if !objects(shapes, &node, &sh("zeroOrMorePath")).is_empty() {
        return Err("zeroOrMorePath");
    }
    if !objects(shapes, &node, &sh("oneOrMorePath")).is_empty() {
        return Err("oneOrMorePath");
    }
    for wrapper in ["inversePath", "zeroOrOnePath"] {
        if let Some(inner) = objects(shapes, &node, &sh(wrapper)).first() {
            return path_depth(shapes, inner);
        }
    }
    if let Some(alternatives) = objects(shapes, &node, &sh("alternativePath")).first() {
        let mut widest = 0;
        for member in &list_members(shapes, &subject_of(alternatives)?)? {
            widest = widest.max(path_depth(shapes, member)?);
        }
        return Ok(widest);
    }
    // A sequence: the blank node is itself the list.
    let mut total = 0usize;
    for member in &list_members(shapes, &node)? {
        total = total
            .checked_add(path_depth(shapes, member)?)
            .ok_or(MALFORMED)?;
    }
    Ok(total)
}

/// The hops a shape reaches from its focus node; `Err` names why it has no bound.
fn shape_depth(shapes: &Graph, shape: &NamedOrBlankNode, visiting: &mut BTreeSet<String>) -> Reach {
    if !visiting.insert(shape.to_string()) {
        return Err("a cycle of shape references");
    }
    let reach = shape_reach(shapes, shape, visiting);
    visiting.remove(&shape.to_string());
    reach
}

fn shape_reach(shapes: &Graph, shape: &NamedOrBlankNode, visiting: &mut BTreeSet<String>) -> Reach {
    // A SPARQL validator written on the shape itself reads without a path we can follow.
    for direct in ["select", "ask"] {
        if !objects(shapes, shape, &sh(direct)).is_empty() {
            return Err("a SPARQL-based validator");
        }
    }
    // A SPARQL target selects its focus nodes with a query that binds `?this`: a write can only
    // change whether a node is targeted when it lies within the query's reach of that node, so
    // the target's reach adds to the reach of the constraints checked on the node. A target
    // that is not a SPARQL select (a custom target type) has no bound.
    let mut target_reach = 0usize;
    for target in objects(shapes, shape, &sh("target")) {
        let described = crate::shapes::ShapesGraph::new(shapes)
            .parse_sparql_constraint(&target)
            .ok_or("a target that is not a SPARQL select")?;
        target_reach = target_reach.max(crate::sparql::reach::select_reach(
            &described.select,
            &described.prefixes,
        )?);
    }
    // A SPARQL constraint reads what its patterns reach from `$this`.
    let mut sparql_reach = 0usize;
    for constraint in objects(shapes, shape, &sh("sparql")) {
        let described = crate::shapes::ShapesGraph::new(shapes)
            .parse_sparql_constraint(&constraint)
            .ok_or("a SPARQL constraint without a sh:select")?;
        sparql_reach = sparql_reach.max(crate::sparql::reach::select_reach(
            &described.select,
            &described.prefixes,
        )?);
    }
    // The path this shape walks from its focus node, then whatever is checked at the
    // end of it: nested property shapes and shapes applied to the value nodes.
    let own = match objects(shapes, shape, &sh("path")).first() {
        Some(path) => path_depth(shapes, path)?,
        None => 0,
    };
    let mut inner = 0usize;
    for property in objects(shapes, shape, &sh("property")) {
        inner = inner.max(shape_depth(shapes, &subject_of(&property)?, visiting)?);
    }
    for combinator in ["node", "not", "qualifiedValueShape"] {
        for target in objects(shapes, shape, &sh(combinator)) {
            inner = inner.max(shape_depth(shapes, &subject_of(&target)?, visiting)?);
        }
    }
    for combinator in ["and", "or", "xone"] {
        for list in objects(shapes, shape, &sh(combinator)) {
            for member in list_members(shapes, &subject_of(&list)?)? {
                inner = inner.max(shape_depth(shapes, &subject_of(&member)?, visiting)?);
            }
        }
    }
    let mut depth = own.checked_add(inner).ok_or(MALFORMED)?.max(sparql_reach);
    depth = depth.checked_add(target_reach).ok_or(MALFORMED)?;
    for comparison in ["equals", "disjoint", "lessThan", "lessThanOrEquals"] {
        if !objects(shapes, shape, &sh(comparison)).is_empty() {
            depth = depth.max(1);
        }
    }
    Ok(depth)
}

/// The focus radius of a shapes graph and, when it has none, every shape and reason that made it so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadiusReport {
    pub radius: FocusRadius,
    /// Every shape (IRI, or blank-node label) with no bound, and why. Empty when bounded.
    pub unbounded_by: Vec<(String, &'static str)>,
}

fn shape_name(subject: &NamedOrBlankNode) -> String {
    match subject {
        NamedOrBlankNode::NamedNode(node) => node.as_str().to_string(),
        NamedOrBlankNode::BlankNode(node) => format!("_:{}", node.as_str()),
    }
}

/// The hops one named shape reaches from its focus node; `Err` names why it has no bound.
pub fn shape_reach_of(shapes: &Graph, iri: &str) -> Result<usize, &'static str> {
    let node = NamedNode::new(iri).map_err(|_| MALFORMED)?;
    shape_depth(
        shapes,
        &NamedOrBlankNode::NamedNode(node),
        &mut BTreeSet::new(),
    )
}

/// [`focus_radius`] with the evidence behind an unbounded answer: every shape that has no bound.
pub fn focus_radius_report(shapes: &Graph) -> RadiusReport {
    let mut subjects: BTreeSet<String> = BTreeSet::new();
    let mut widest = 0usize;
    let mut unbounded_by = Vec::new();
    // A `sh:sparql` constraint and a `sh:target` are read through the shape that owns them
    // (above), never as shapes of their own: their `sh:select` is not a validator on a shape.
    let owned: BTreeSet<String> = ["sparql", "target"]
        .into_iter()
        .flat_map(|predicate| {
            shapes
                .iter()
                .filter(move |triple| triple.predicate == sh(predicate).as_ref())
                .map(|triple| triple.object.to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    for triple in shapes.iter() {
        if !triple.predicate.as_str().starts_with(SH) {
            continue;
        }
        let subject = triple.subject.into_owned();
        if owned.contains(&subject.to_string()) {
            continue;
        }
        if !subjects.insert(subject.to_string()) {
            continue;
        }
        match shape_depth(shapes, &subject, &mut BTreeSet::new()) {
            Ok(reach) => widest = widest.max(reach),
            Err(reason) => unbounded_by.push((shape_name(&subject), reason)),
        }
    }
    unbounded_by.sort();
    let radius = if unbounded_by.is_empty() {
        FocusRadius::Bounded(2 * (widest + 1) - 1)
    } else {
        FocusRadius::Unbounded
    };
    RadiusReport {
        radius,
        unbounded_by,
    }
}

/// The focus radius of a shapes graph: the widest reach of any of its shapes.
///
/// A constraint that reads a value node's own data (class, node, datatype of what a path
/// reaches) adds one hop to the path, and the triples a path walks from a focus node that is
/// itself `depth - 1` hops from the write add that much again, so the radius is
/// `2 * (reach + 1) - 1`.
pub fn focus_radius(shapes: &Graph) -> FocusRadius {
    focus_radius_report(shapes).radius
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
        let sequence =
            radius("ex:S a sh:NodeShape ; sh:property [ sh:path ( ex:a ex:b ) ; sh:minCount 1 ] .");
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
    fn a_sparql_constraint_reaches_as_far_as_its_patterns() {
        let one = radius(
            "ex:S a sh:NodeShape ; sh:sparql [ sh:select \"SELECT $this WHERE { $this <http://example.org/p> ?o . FILTER (?o > 1) }\" ] .",
        );
        let two = radius(
            "ex:S a sh:NodeShape ; sh:sparql [ sh:select \"SELECT $this WHERE { $this <http://example.org/p> ?a . ?a <http://example.org/q> ?b }\" ] .",
        );
        assert_eq!(one, FocusRadius::Bounded(3));
        assert_eq!(two, FocusRadius::Bounded(5));
    }

    // spec: MEDULLA-TYPED-PACKS-R051.2
    #[test]
    fn a_sparql_target_adds_its_reach_to_the_constraint_reach() {
        let target = "sh:target [ a sh:SPARQLTarget ; sh:select \"SELECT ?this WHERE { ?this <http://example.org/manager> ?m . ?m <http://example.org/status> <http://example.org/Flagged> }\" ]";
        // The target reaches two hops and the constraint one: reach 3, radius 2 * (3 + 1) - 1.
        let bounded = radius(&format!(
            "ex:S a sh:NodeShape ; {target} ; sh:property [ sh:path ex:badge ; sh:minCount 1 ] ."
        ));
        assert_eq!(bounded, FocusRadius::Bounded(7));
        // A target alone is its own reach.
        assert_eq!(
            radius(&format!("ex:S a sh:NodeShape ; {target} .")),
            FocusRadius::Bounded(5)
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R051.2
    #[test]
    fn a_sparql_target_that_cannot_be_walked_stays_unbounded() {
        assert_eq!(
            radius("ex:S a sh:NodeShape ; sh:target [ sh:select \"SELECT ?this WHERE { ?this ?p ?o . ?x ?q ?y }\" ] ."),
            FocusRadius::Unbounded
        );
        assert_eq!(
            radius("ex:S a sh:NodeShape ; sh:target ex:CustomTarget ."),
            FocusRadius::Unbounded
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R051.2
    #[test]
    fn a_constraint_or_target_node_is_read_through_its_shape_not_as_a_shape() {
        let shapes = graph_from_turtle(
            "@prefix sh: <http://www.w3.org/ns/shacl#> .\n@prefix ex: <http://example.org/> .\n\
             ex:S a sh:NodeShape ; sh:sparql [ sh:select \"SELECT $this WHERE { $this <http://example.org/p> ?o }\" ] .",
        )
        .unwrap();
        let report = focus_radius_report(&shapes);
        assert_eq!(report.unbounded_by, Vec::new());
        assert_eq!(report.radius, FocusRadius::Bounded(3));
    }

    #[test]
    fn an_unbounded_path_or_a_sparql_constraint_has_no_radius() {
        assert_eq!(
            radius("ex:S a sh:NodeShape ; sh:property [ sh:path [ sh:oneOrMorePath ex:a ] ; sh:minCount 1 ] ."),
            FocusRadius::Unbounded
        );
        assert_eq!(
            radius("ex:S a sh:NodeShape ; sh:sparql [ sh:select \"SELECT $this WHERE { $this ?p ?o . ?x ?q ?y }\" ] ."),
            FocusRadius::Unbounded
        );
    }

    #[test]
    fn an_unbounded_report_names_the_shape_and_the_reason() {
        let shapes = graph_from_turtle(
            "@prefix sh: <http://www.w3.org/ns/shacl#> .\n@prefix ex: <http://example.org/> .\n\
             ex:Deep a sh:NodeShape ; sh:property [ sh:path [ sh:oneOrMorePath ex:a ] ; sh:minCount 1 ] .\n\
             ex:Query a sh:NodeShape ; sh:sparql [ sh:select \"SELECT $this WHERE { $this ?p ?o . ?x ?q ?y }\" ] .",
        )
        .unwrap();
        let report = focus_radius_report(&shapes);
        assert_eq!(report.radius, FocusRadius::Unbounded);
        let named: Vec<(&str, &str)> = report
            .unbounded_by
            .iter()
            .filter(|(shape, _)| !shape.starts_with("_:"))
            .map(|(shape, reason)| (shape.as_str(), *reason))
            .collect();
        assert_eq!(
            named,
            vec![
                ("http://example.org/Deep", "oneOrMorePath"),
                (
                    "http://example.org/Query",
                    "a pattern that does not connect to $this"
                ),
            ]
        );
    }

    /// The core shapes that were SPARQL-bound read only what their patterns reach from `$this`.
    #[test]
    fn the_core_sparql_shapes_have_a_bounded_reach() {
        let core = "https://knuckles-team.github.io/ontology/core#";
        let files: [(&str, &str, usize); 6] = [
            (
                include_str!("../../medulla-core/ontology/business_ops-v1.shapes.ttl"),
                "ApprovalRuleShape",
                1,
            ),
            (
                include_str!("../../medulla-core/ontology/state-machines-v1.shapes.ttl"),
                "CurrentStateShape",
                2,
            ),
            (
                include_str!("../../medulla-core/ontology/machine-v1.shapes.ttl"),
                "MachineComponentOwnerShape",
                1,
            ),
            (
                include_str!("../../medulla-core/ontology/orchestration-v1.shapes.ttl"),
                "MeasuredModelFactShape",
                1,
            ),
            (
                include_str!("../../medulla-core/ontology/business_ops-v1.shapes.ttl"),
                "RefundShape",
                2,
            ),
            (
                include_str!("../../medulla-core/ontology/orchestration-v1.shapes.ttl"),
                "RunTraceCompletedShape",
                1,
            ),
        ];
        for (document, shape, expected) in files {
            let shapes = graph_from_turtle(document).unwrap();
            assert_eq!(
                shape_reach_of(&shapes, &format!("{core}{shape}")),
                Ok(expected),
                "{shape}"
            );
        }
    }
}
