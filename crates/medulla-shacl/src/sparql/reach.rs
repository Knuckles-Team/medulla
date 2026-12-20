//! How many hops of data a `sh:sparql` constraint reads from `$this`
//! (MEDULLA-TYPED-PACKS-R051.2).
//!
//! A constraint's query reads only what its triple patterns match. Every pattern of the
//! query is an edge between two nodes (a variable, a blank node or an IRI) of a graph
//! whose root is `$this`; a pattern's edge costs one hop, a property path its own depth. The
//! reach of the constraint is the farthest edge from `$this`. A pattern that does not connect to
//! `$this`, a property path of unbounded length, a sub-query, an aggregate, a `GRAPH` or
//! `SERVICE` clause, or an `EXISTS` nested in an expression this analysis does not walk has no
//! bound, and the constraint then keeps the full-graph check.

use std::collections::BTreeMap;

use spargebra::algebra::{Expression, GraphPattern, PropertyPathExpression};
use spargebra::term::{NamedNodePattern, TermPattern};

use super::parse_prefixed;

/// One pattern: its two ends (a literal end is a leaf and joins nothing) and its hops.
struct Edge {
    from: Option<String>,
    to: Option<String>,
    hops: usize,
}

type Bound<T> = Result<T, &'static str>;

/// The hops from `$this` the query reads; `Err` names why it has no bound.
pub fn select_reach(query_text: &str, prefixes: &[(String, String)]) -> Bound<usize> {
    let query =
        parse_prefixed(query_text, prefixes).map_err(|_| "an unparseable SPARQL constraint")?;
    let spargebra::Query::Select { pattern, .. } = query else {
        return Err("a SPARQL constraint that is not a SELECT");
    };
    let mut edges = Vec::new();
    collect(peel(&pattern), &mut edges)?;
    reach_of(&edges)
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
                });
                // A predicate variable is a label, never a node of the walk.
                let _: &NamedNodePattern = &triple.predicate;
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
fn reach_of(edges: &[Edge]) -> Bound<usize> {
    const THIS: &str = "?this";
    let mut distance: BTreeMap<&str, usize> = BTreeMap::from([(THIS, 0)]);
    // Relax until stable: the graph is a handful of patterns.
    loop {
        let mut changed = false;
        for edge in edges {
            let (Some(from), Some(to)) = (edge.from.as_deref(), edge.to.as_deref()) else {
                continue;
            };
            for (near, far) in [(from, to), (to, from)] {
                let Some(&known) = distance.get(near) else {
                    continue;
                };
                let through = known.saturating_add(edge.hops);
                if distance.get(far).is_none_or(|&held| through < held) {
                    distance.insert(far, through);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut reach = 0usize;
    for edge in edges {
        let near = [edge.from.as_deref(), edge.to.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(|node| distance.get(node).copied())
            .min()
            .ok_or("a pattern that does not connect to $this")?;
        reach = reach.max(near.saturating_add(edge.hops));
    }
    Ok(reach)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reach(body: &str) -> Bound<usize> {
        select_reach(
            &format!("PREFIX ex: <http://example.org/>\nSELECT $this WHERE {{ {body} }}"),
            &[],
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

    #[test]
    fn what_cannot_be_bounded_is_refused() {
        assert!(reach("$this ex:p+ ?o").is_err());
        assert!(reach("$this ex:p ?o . ?x ex:q ?y").is_err());
        assert!(reach("{ SELECT ?o WHERE { $this ex:p ?o } }").is_err());
    }
}
