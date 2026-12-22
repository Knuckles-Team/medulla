//! Which triples a `sh:sparql` constraint can match (MEDULLA-DURABLE-KERNEL-R064.2).
//!
//! The answer of a query changes only when a triple one of its patterns can match is written or
//! removed. The walk names those triples by predicate, and an `rdf:type` triple by its class
//! where the pattern names it. A form the evaluator refuses, or one this walk does not know,
//! reads anything: the constraint is then checked at every write, and a query that cannot be
//! evaluated goes on refusing every write.

use spargebra::algebra::{
    AggregateExpression, AggregateFunction, Expression, Function, GraphPattern,
    PropertyPathExpression,
};
use spargebra::term::{NamedNodePattern, TermPattern, TriplePattern};

use super::{is_protected_var, parse_prefixed};
use crate::reads::Reads;
use crate::vocab::RDF_TYPE;

/// The triples `query_text` can match.
pub fn select_reads(query_text: &str, prefixes: &[(String, String)]) -> Reads {
    match parse_prefixed(query_text, prefixes) {
        Ok(spargebra::Query::Select { pattern, .. }) => {
            let mut reads = Reads::default();
            pattern_reads(&pattern, &mut reads);
            reads
        }
        _ => Reads::anything(),
    }
}

/// The triples a walk of `path` from a known node follows, in either direction.
pub fn path_reads(path: &PropertyPathExpression, reads: &mut Reads) {
    match path {
        PropertyPathExpression::NamedNode(predicate) => reads.predicate(predicate.clone()),
        PropertyPathExpression::Reverse(inner)
        | PropertyPathExpression::ZeroOrMore(inner)
        | PropertyPathExpression::OneOrMore(inner)
        | PropertyPathExpression::ZeroOrOne(inner) => path_reads(inner, reads),
        PropertyPathExpression::Sequence(left, right)
        | PropertyPathExpression::Alternative(left, right) => {
            path_reads(left, reads);
            path_reads(right, reads);
        }
        PropertyPathExpression::NegatedPropertySet(_) => reads.all(),
    }
}

/// Whether `path` can have no step: between two free ends it then pairs every node of the graph
/// with itself, whatever triple names the node.
fn can_be_empty(path: &PropertyPathExpression) -> bool {
    match path {
        PropertyPathExpression::ZeroOrMore(_) | PropertyPathExpression::ZeroOrOne(_) => true,
        PropertyPathExpression::Reverse(inner) | PropertyPathExpression::OneOrMore(inner) => {
            can_be_empty(inner)
        }
        PropertyPathExpression::Sequence(left, right) => can_be_empty(left) && can_be_empty(right),
        PropertyPathExpression::Alternative(left, right) => {
            can_be_empty(left) || can_be_empty(right)
        }
        PropertyPathExpression::NamedNode(_) | PropertyPathExpression::NegatedPropertySet(_) => {
            false
        }
    }
}

fn triple_reads(triple: &TriplePattern, reads: &mut Reads) {
    let NamedNodePattern::NamedNode(predicate) = &triple.predicate else {
        return reads.all();
    };
    match &triple.object {
        TermPattern::NamedNode(class) if predicate.as_str() == RDF_TYPE => {
            reads.class(class.clone());
        }
        _ => reads.predicate(predicate.clone()),
    }
}

fn pattern_reads(pattern: &GraphPattern, reads: &mut Reads) {
    match pattern {
        GraphPattern::Bgp { patterns } => {
            for triple in patterns {
                triple_reads(triple, reads);
            }
        }
        GraphPattern::Path { path, .. } => {
            if can_be_empty(path) {
                return reads.all();
            }
            path_reads(path, reads);
        }
        GraphPattern::Join { left, right } | GraphPattern::Union { left, right } => {
            pattern_reads(left, reads);
            pattern_reads(right, reads);
        }
        GraphPattern::LeftJoin {
            left,
            right,
            expression,
        } => {
            pattern_reads(left, reads);
            pattern_reads(right, reads);
            if let Some(expression) = expression {
                expression_reads(expression, reads);
            }
        }
        GraphPattern::Filter { expr, inner } => {
            pattern_reads(inner, reads);
            expression_reads(expr, reads);
        }
        GraphPattern::Extend {
            inner,
            variable,
            expression,
        } => {
            if is_protected_var(variable.as_str()) {
                return reads.all();
            }
            pattern_reads(inner, reads);
            expression_reads(expression, reads);
        }
        GraphPattern::Group {
            inner, aggregates, ..
        } => {
            pattern_reads(inner, reads);
            for (variable, aggregate) in aggregates {
                if is_protected_var(variable.as_str()) {
                    return reads.all();
                }
                aggregate_reads(aggregate, reads);
            }
        }
        GraphPattern::Project { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Slice { inner, .. } => pattern_reads(inner, reads),
        // `GRAPH`, `MINUS`, `VALUES`, `SERVICE`, and any form added later.
        _ => reads.all(),
    }
}

fn aggregate_reads(aggregate: &AggregateExpression, reads: &mut Reads) {
    match aggregate {
        AggregateExpression::CountSolutions { .. } => {}
        AggregateExpression::FunctionCall {
            name: AggregateFunction::Count,
            expr,
            ..
        } => expression_reads(expr, reads),
        AggregateExpression::FunctionCall { .. } => reads.all(),
    }
}

fn expression_reads(expression: &Expression, reads: &mut Reads) {
    match expression {
        Expression::NamedNode(_)
        | Expression::Literal(_)
        | Expression::Variable(_)
        | Expression::Bound(_) => {}
        Expression::Not(inner) | Expression::UnaryPlus(inner) | Expression::UnaryMinus(inner) => {
            expression_reads(inner, reads);
        }
        Expression::And(left, right)
        | Expression::Or(left, right)
        | Expression::Equal(left, right)
        | Expression::SameTerm(left, right)
        | Expression::Greater(left, right)
        | Expression::GreaterOrEqual(left, right)
        | Expression::Less(left, right)
        | Expression::LessOrEqual(left, right)
        | Expression::Add(left, right)
        | Expression::Subtract(left, right)
        | Expression::Multiply(left, right) => {
            expression_reads(left, reads);
            expression_reads(right, reads);
        }
        Expression::In(subject, members) => {
            expression_reads(subject, reads);
            for member in members {
                expression_reads(member, reads);
            }
        }
        Expression::Exists(pattern) => pattern_reads(pattern, reads),
        Expression::FunctionCall(function, arguments) if is_evaluated(function) => {
            for argument in arguments {
                expression_reads(argument, reads);
            }
        }
        // `IF`, `COALESCE`, division and the functions the evaluator refuses.
        _ => reads.all(),
    }
}

/// The functions [`super::expression`] evaluates.
fn is_evaluated(function: &Function) -> bool {
    matches!(
        function,
        Function::IsIri
            | Function::IsBlank
            | Function::IsLiteral
            | Function::IsNumeric
            | Function::Str
            | Function::Lang
            | Function::Datatype
            | Function::LangMatches
            | Function::Regex
            | Function::Contains
            | Function::StrStarts
            | Function::StrEnds
            | Function::UCase
            | Function::LCase
            | Function::StrLen
    )
}
