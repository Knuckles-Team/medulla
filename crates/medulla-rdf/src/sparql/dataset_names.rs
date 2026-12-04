//! The graph names a SPARQL query itself holds: its `FROM` and `FROM NAMED` clauses and the
//! constants of its `GRAPH <iri>` patterns (MEDULLA-FEDERATED-QUERY-R746.2). The served
//! method unions them with the request's dataset parameters, checks the caller's access to
//! each name and then evaluates the query over exactly those graphs.

use spargebra::algebra::{Expression, GraphPattern};
use spargebra::term::NamedNodePattern;

/// The graph names one query holds, each once and in first-seen order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueryGraphNames {
    /// The IRIs of the `FROM` clauses.
    pub from: Vec<String>,
    /// The IRIs of the `FROM NAMED` clauses.
    pub from_named: Vec<String>,
    /// The IRI constants of the `GRAPH <iri>` patterns, in any nesting.
    pub graph_constants: Vec<String>,
}

/// Parse `query` and list the graph names it holds. A query that does not parse refuses with
/// the parser's text.
pub fn query_graph_names(query: &str) -> Result<QueryGraphNames, String> {
    let parsed = super::parse_query(query)?;
    let mut names = QueryGraphNames::default();
    if let Some(dataset) = parsed.dataset() {
        for graph in &dataset.default {
            push_once(&mut names.from, graph.as_str());
        }
        for graph in dataset.named.iter().flatten() {
            push_once(&mut names.from_named, graph.as_str());
        }
    }
    let pattern = match &parsed {
        spargebra::Query::Select { pattern, .. }
        | spargebra::Query::Construct { pattern, .. }
        | spargebra::Query::Describe { pattern, .. }
        | spargebra::Query::Ask { pattern, .. } => pattern,
    };
    walk_pattern(pattern, &mut names.graph_constants);
    Ok(names)
}

fn push_once(into: &mut Vec<String>, name: &str) {
    if !into.iter().any(|seen| seen == name) {
        into.push(name.to_string());
    }
}

fn walk_pattern(pattern: &GraphPattern, out: &mut Vec<String>) {
    match pattern {
        GraphPattern::Graph { name, inner } => {
            if let NamedNodePattern::NamedNode(node) = name {
                push_once(out, node.as_str());
            }
            walk_pattern(inner, out);
        }
        GraphPattern::Join { left, right }
        | GraphPattern::Union { left, right }
        | GraphPattern::Minus { left, right } => {
            walk_pattern(left, out);
            walk_pattern(right, out);
        }
        GraphPattern::LeftJoin {
            left,
            right,
            expression,
        } => {
            walk_pattern(left, out);
            walk_pattern(right, out);
            if let Some(expression) = expression {
                walk_expression(expression, out);
            }
        }
        // A filter or a bind follows the patterns it applies to in the query text, so the
        // inner pattern is read first to keep the names in first-seen order.
        GraphPattern::Filter { expr, inner } => {
            walk_pattern(inner, out);
            walk_expression(expr, out);
        }
        GraphPattern::Extend {
            inner, expression, ..
        } => {
            walk_pattern(inner, out);
            walk_expression(expression, out);
        }
        GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Project { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Slice { inner, .. }
        | GraphPattern::Group { inner, .. }
        | GraphPattern::Service { inner, .. } => walk_pattern(inner, out),
        GraphPattern::Bgp { .. } | GraphPattern::Path { .. } | GraphPattern::Values { .. } => {}
    }
}

fn walk_expression(expression: &Expression, out: &mut Vec<String>) {
    match expression {
        Expression::Exists(pattern) => walk_pattern(pattern, out),
        Expression::Or(a, b)
        | Expression::And(a, b)
        | Expression::Equal(a, b)
        | Expression::SameTerm(a, b)
        | Expression::Greater(a, b)
        | Expression::GreaterOrEqual(a, b)
        | Expression::Less(a, b)
        | Expression::LessOrEqual(a, b)
        | Expression::Add(a, b)
        | Expression::Subtract(a, b)
        | Expression::Multiply(a, b)
        | Expression::Divide(a, b) => {
            walk_expression(a, out);
            walk_expression(b, out);
        }
        Expression::In(first, rest) => {
            walk_expression(first, out);
            rest.iter().for_each(|item| walk_expression(item, out));
        }
        Expression::UnaryPlus(inner) | Expression::UnaryMinus(inner) | Expression::Not(inner) => {
            walk_expression(inner, out)
        }
        Expression::If(a, b, c) => {
            walk_expression(a, out);
            walk_expression(b, out);
            walk_expression(c, out);
        }
        Expression::Coalesce(items) | Expression::FunctionCall(_, items) => {
            items.iter().for_each(|item| walk_expression(item, out))
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R746.2
    #[test]
    fn from_from_named_and_graph_constants_are_listed_once() {
        let names = query_graph_names(
            "SELECT * FROM <http://ex/a> FROM <http://ex/a> FROM NAMED <http://ex/b> WHERE { \
             ?s ?p ?o . GRAPH <http://ex/c> { ?s ?p ?o } GRAPH ?g { ?s ?p ?o } \
             FILTER EXISTS { GRAPH <http://ex/d#x%2F> { ?s ?p ?o } } }",
        )
        .expect("parses");
        assert_eq!(names.from, vec!["http://ex/a"]);
        assert_eq!(names.from_named, vec!["http://ex/b"]);
        assert_eq!(
            names.graph_constants,
            vec!["http://ex/c", "http://ex/d#x%2F"]
        );
        assert_eq!(
            query_graph_names("ASK { ?s ?p ?o }").expect("parses"),
            QueryGraphNames::default()
        );
    }
}
