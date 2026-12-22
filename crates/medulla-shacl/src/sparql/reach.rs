//! How many hops of data a `sh:sparql` constraint reads from `$this`
//! (MEDULLA-TYPED-PACKS-R051.2).
//!
//! A constraint's query reads only what its triple patterns match. Every pattern of the
//! query is an edge between two nodes (a variable, a blank node or an IRI) of a graph
//! whose root is `$this`; a pattern's edge costs one hop, a property path its own depth. The
//! reach of the constraint is the farthest edge from `$this`. A pattern that does not connect to
//! `$this`, a property path of unbounded length, a sub-query, an aggregate, a `GRAPH` or
//! `SERVICE` clause, or an `EXISTS` nested in an expression this analysis does not walk has no
//! bound, and the constraint then keeps the full-graph check. Past an `rdf:type` edge the bounded
//! read follows outgoing edges only ([`crate::radius::step`]), so a pattern that connects to
//! `$this` through the other instances of a class does not connect.

use std::collections::BTreeMap;

use spargebra::algebra::{Expression, GraphPattern, PropertyPathExpression};
use spargebra::term::{NamedNodePattern, TermPattern};

use super::parse_prefixed;
use crate::radius::step;
use crate::vocab::RDF_TYPE;

/// One pattern: its two ends (a literal end is a leaf and joins nothing) and its hops.
struct Edge {
    from: Option<String>,
    to: Option<String>,
    hops: usize,
    /// The predicate or path between the ends.
    path: PropertyPathExpression,
}

impl Edge {
    /// The walks of the edge from one of its ends to the other, each with whether it runs against
    /// the path.
    fn walks(&self) -> [(Option<&str>, Option<&str>, bool); 2] {
        let (from, to) = (self.from.as_deref(), self.to.as_deref());
        [(from, to, false), (to, from, true)]
    }
}

/// Whether a walk over `path` has followed an `rdf:type` edge at its end, given whether it had at
/// its start; `None` when the bounded read does not follow the path ([`crate::radius::step`]).
fn walk(path: &PropertyPathExpression, inverse: bool, crossed: bool) -> Option<bool> {
    match path {
        PropertyPathExpression::NamedNode(predicate) => {
            step(predicate.as_str() == RDF_TYPE, inverse, crossed)
        }
        PropertyPathExpression::NegatedPropertySet(names) => {
            let typed = !names.iter().any(|name| name.as_str() == RDF_TYPE);
            step(typed, inverse, crossed)
        }
        PropertyPathExpression::Reverse(inner) => walk(inner, !inverse, crossed),
        PropertyPathExpression::Sequence(first, second) => {
            let (head, tail) = if inverse {
                (second, first)
            } else {
                (first, second)
            };
            walk(tail, inverse, walk(head, inverse, crossed)?)
        }
        PropertyPathExpression::Alternative(left, right) => {
            let (left, right) = (
                walk(left, inverse, crossed)?,
                walk(right, inverse, crossed)?,
            );
            Some(left || right)
        }
        PropertyPathExpression::ZeroOrOne(inner)
        | PropertyPathExpression::ZeroOrMore(inner)
        | PropertyPathExpression::OneOrMore(inner) => walk(inner, inverse, crossed),
    }
}

type Bound<T> = Result<T, &'static str>;

/// The hops from `$this` the query reads; `Err` names why it has no bound. `crossed` is whether
/// the walk to `$this` followed an `rdf:type` edge.
pub fn select_reach(
    query_text: &str,
    prefixes: &[(String, String)],
    crossed: bool,
) -> Bound<usize> {
    let query =
        parse_prefixed(query_text, prefixes).map_err(|_| "an unparseable SPARQL constraint")?;
    let spargebra::Query::Select { pattern, .. } = query else {
        return Err("a SPARQL constraint that is not a SELECT");
    };
    let mut edges = Vec::new();
    collect(peel(&pattern), &mut edges)?;
    reach_of(&edges, crossed)
}

/// The solution modifiers around the pattern of the one top-level SELECT: a second projection
/// is a sub-query and stays in the pattern, where it is refused.
fn peel(mut pattern: &GraphPattern) -> &GraphPattern {
    let mut projected = false;
    loop {
        pattern = match pattern {
            GraphPattern::Project { inner, .. } if !projected => {
                projected = true;
                inner
            }
            GraphPattern::Distinct { inner }
            | GraphPattern::Reduced { inner }
            | GraphPattern::Slice { inner, .. }
            | GraphPattern::OrderBy { inner, .. } => inner,
            other => return other,
        };
    }
}

fn node_of(term: &TermPattern) -> Bound<Option<String>> {
    match term {
        TermPattern::Variable(variable) => Ok(Some(format!("?{}", variable.as_str()))),
        TermPattern::NamedNode(node) => Ok(Some(node.to_string())),
        TermPattern::BlankNode(node) => Ok(Some(node.to_string())),
        TermPattern::Literal(_) => Ok(None),
        #[allow(unreachable_patterns)]
        _ => Err("a quoted triple pattern"),
    }
}

/// The path of a triple pattern's predicate. A predicate variable is a label, never a node of the
/// walk, and matches every predicate.
fn predicate_path(predicate: &NamedNodePattern) -> PropertyPathExpression {
    match predicate {
        NamedNodePattern::NamedNode(node) => PropertyPathExpression::NamedNode(node.clone()),
        NamedNodePattern::Variable(_) => PropertyPathExpression::NegatedPropertySet(Vec::new()),
    }
}

fn path_hops(path: &PropertyPathExpression) -> Bound<usize> {
    match path {
        PropertyPathExpression::NamedNode(_) | PropertyPathExpression::NegatedPropertySet(_) => {
            Ok(1)
        }
        PropertyPathExpression::Reverse(inner) | PropertyPathExpression::ZeroOrOne(inner) => {
            path_hops(inner)
        }
        PropertyPathExpression::Sequence(first, second) => path_hops(first)?
            .checked_add(path_hops(second)?)
            .ok_or("a property path too long to count"),
        PropertyPathExpression::Alternative(first, second) => {
            Ok(path_hops(first)?.max(path_hops(second)?))
        }
        PropertyPathExpression::ZeroOrMore(_) | PropertyPathExpression::OneOrMore(_) => {
            Err("a property path of unbounded length")
        }
    }
}

fn collect(pattern: &GraphPattern, edges: &mut Vec<Edge>) -> Bound<()> {
    match pattern {
        GraphPattern::Bgp { patterns } => {
            for triple in patterns {
                edges.push(Edge {
                    from: node_of(&triple.subject)?,
                    to: node_of(&triple.object)?,
                    hops: 1,
                    path: predicate_path(&triple.predicate),
                });
            }
            Ok(())
        }
        GraphPattern::Path {
            subject,
            path,
            object,
        } => {
            edges.push(Edge {
                from: node_of(subject)?,
                to: node_of(object)?,
                hops: path_hops(path)?,
                path: path.clone(),
            });
            Ok(())
        }
        GraphPattern::Join { left, right }
        | GraphPattern::Union { left, right }
        | GraphPattern::Minus { left, right } => {
            collect(left, edges)?;
            collect(right, edges)
        }
        GraphPattern::LeftJoin {
            left,
            right,
            expression,
        } => {
            collect(left, edges)?;
            collect(right, edges)?;
            expression
                .as_ref()
                .map_or(Ok(()), |e| expression_edges(e, edges))
        }
        GraphPattern::Filter { expr, inner } => {
            expression_edges(expr, edges)?;
            collect(inner, edges)
        }
        GraphPattern::Extend {
            inner, expression, ..
        } => {
            expression_edges(expression, edges)?;
            collect(inner, edges)
        }
        GraphPattern::Values { .. } => Ok(()),
        GraphPattern::Distinct { inner } | GraphPattern::Reduced { inner } => collect(inner, edges),
        GraphPattern::Project { .. } => Err("a sub-query"),
        GraphPattern::Group { .. } => Err("an aggregate"),
        GraphPattern::Graph { .. } => Err("a GRAPH clause"),
        GraphPattern::Service { .. } => Err("a SERVICE clause"),
        _ => Err("a SPARQL form this analysis does not walk"),
    }
}

/// The patterns an expression carries: `EXISTS` and `NOT EXISTS`, through `&&`, `||` and `!`.
/// An `EXISTS` anywhere else in an expression is a form this analysis does not walk.
fn expression_edges(expression: &Expression, edges: &mut Vec<Edge>) -> Bound<()> {
    match expression {
        Expression::Exists(pattern) => collect(pattern, edges),
        Expression::And(left, right) | Expression::Or(left, right) => {
            expression_edges(left, edges)?;
            expression_edges(right, edges)
        }
        Expression::Not(inner) => expression_edges(inner, edges),
        other if other.to_string().contains("EXISTS") => {
            Err("an EXISTS nested in an expression this analysis does not walk")
        }
        _ => Ok(()),
    }
}

/// The farthest edge from `$this`, by shortest weighted distance to the nearer end of each edge.
fn reach_of(edges: &[Edge], crossed: bool) -> Bound<usize> {
    const THIS: &str = "?this";
    // A node is keyed with whether the walk that reached it followed an `rdf:type` edge.
    let mut distance: BTreeMap<(&str, bool), usize> = BTreeMap::from([((THIS, crossed), 0)]);
    // Relax until stable: the graph is a handful of patterns.
    while edges.iter().any(|edge| relax(edge, &mut distance)) {}
    let mut reach = 0usize;
    for edge in edges {
        let near = edge
            .walks()
            .into_iter()
            .filter_map(|(near, _, inverse)| Some((near?, inverse)))
            .flat_map(|(near, inverse)| [(near, inverse, false), (near, inverse, true)])
            .filter(|(_, inverse, crossed)| walk(&edge.path, *inverse, *crossed).is_some())
            .filter_map(|(near, _, crossed)| distance.get(&(near, crossed)).copied())
            .min()
            .ok_or("a pattern that does not connect to $this")?;
        reach = reach.max(near.saturating_add(edge.hops));
    }
    Ok(reach)
}

/// Shorten the distances `edge` gives its ends; whether one changed.
fn relax<'a>(edge: &'a Edge, distance: &mut BTreeMap<(&'a str, bool), usize>) -> bool {
    let mut changed = false;
    for (near, far, inverse) in edge.walks() {
        let (Some(near), Some(far)) = (near, far) else {
            continue;
        };
        for crossed in [false, true] {
            let Some(&known) = distance.get(&(near, crossed)) else {
                continue;
            };
            let Some(after) = walk(&edge.path, inverse, crossed) else {
                continue;
            };
            let through = known.saturating_add(edge.hops);
            if distance
                .get(&(far, after))
                .is_none_or(|&held| through < held)
            {
                distance.insert((far, after), through);
                changed = true;
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reach(body: &str) -> Bound<usize> {
        select_reach(
            &format!("PREFIX ex: <http://example.org/>\nSELECT $this WHERE {{ {body} }}"),
            &[],
            false,
        )
    }

    #[test]
    fn a_pattern_on_this_reaches_one_hop() {
        assert_eq!(reach("$this ex:p ?o . FILTER (?o > 1)"), Ok(1));
    }

    #[test]
    fn a_chain_adds_its_hops_and_an_incoming_edge_counts() {
        assert_eq!(reach("$this ex:p ?a . ?a ex:q ?b"), Ok(2));
        assert_eq!(
            reach("OPTIONAL { ?owner ex:has $this } FILTER (!BOUND(?owner))"),
            Ok(1)
        );
        assert_eq!(reach("$this ex:p/ex:q ?b"), Ok(2));
    }

    #[test]
    fn a_not_exists_pattern_is_walked() {
        assert_eq!(
            reach("$this ex:p ?a . FILTER NOT EXISTS { ?a ex:q ?b . ?b ex:r ?c }"),
            Ok(3)
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R051.2
    #[test]
    fn a_pattern_that_walks_back_from_a_class_is_refused() {
        assert_eq!(reach("$this a ex:C . $this ex:p ?o"), Ok(1));
        assert_eq!(reach("$this ex:p ?a . ?a a ?k . ?k ex:q ?b"), Ok(3));
        assert_eq!(reach("$this ?p ?o"), Ok(1));
        assert!(reach("?x a $this").is_err());
        assert!(reach("$this a ?k . ?x a ?k").is_err());
        assert!(reach("$this a ?k . ?x ex:q ?k").is_err());
        assert!(reach("$this a/^ex:p ?x").is_err());
        assert!(reach("?x ?p $this").is_err());
        // Each branch of an alternative must be followed, whichever comes first.
        assert!(reach("$this a|^a ?x").is_err());
        // Another walk that reaches the same instance bounds the pattern.
        assert_eq!(reach("$this a ?k . $this ex:p ?x . ?x a ?k"), Ok(2));
    }

    #[test]
    fn what_cannot_be_bounded_is_refused() {
        assert!(reach("$this ex:p+ ?o").is_err());
        assert!(reach("$this ex:p ?o . ?x ex:q ?y").is_err());
        assert!(reach("{ SELECT ?o WHERE { $this ex:p ?o } }").is_err());
    }
}
