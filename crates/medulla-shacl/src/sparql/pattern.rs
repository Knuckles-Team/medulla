use medulla_rdf::oxrdf::{Graph, NamedNode, NamedOrBlankNodeRef, Term};
use spargebra::algebra::{AggregateExpression, AggregateFunction, Expression, GraphPattern};
use spargebra::term::{NamedNodePattern, TermPattern, TriplePattern};

use super::expression::{eval_filter, eval_term};
use super::{Ctx, Solution};

/// Evaluate a WHERE-clause graph pattern, threading pre-bound variables into
/// every base case.
pub(super) fn eval_pattern(
    ctx: &Ctx,
    pattern: &GraphPattern,
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    match pattern {
        GraphPattern::Bgp { .. }
        | GraphPattern::Join { .. }
        | GraphPattern::LeftJoin { .. }
        | GraphPattern::Filter { .. }
        | GraphPattern::Union { .. } => eval_pattern_basic(ctx, pattern, init),
        GraphPattern::Graph { .. }
        | GraphPattern::Extend { .. }
        | GraphPattern::Project { .. }
        | GraphPattern::Distinct { .. }
        | GraphPattern::Reduced { .. }
        | GraphPattern::OrderBy { .. }
        | GraphPattern::Slice { .. } => eval_pattern_transform(ctx, pattern, init),
        GraphPattern::Group {
            inner,
            variables,
            aggregates,
        } => eval_group(ctx, inner, variables, aggregates, init),
        GraphPattern::Path {
            subject,
            path,
            object,
        } => super::path::eval_path(ctx.active, subject, path, object, init),
        GraphPattern::Minus { .. } | GraphPattern::Values { .. } | GraphPattern::Service { .. } => {
            eval_pattern_unsupported(pattern)
        }
    }
}

fn eval_pattern_basic(
    ctx: &Ctx,
    pattern: &GraphPattern,
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    match pattern {
        GraphPattern::Bgp { patterns } => eval_bgp(ctx, patterns, init),
        GraphPattern::Join { left, right } => eval_join(ctx, left, right, init),
        GraphPattern::LeftJoin {
            left,
            right,
            expression,
        } => eval_left_join(ctx, left, right, expression.as_ref(), init),
        GraphPattern::Filter { expr, inner } => eval_filter_pattern(ctx, expr, inner, init),
        GraphPattern::Union { left, right } => eval_union(ctx, left, right, init),
        _ => Err("sh:sparql: invalid basic pattern dispatch".to_string()),
    }
}

fn eval_bgp(
    ctx: &Ctx,
    patterns: &[TriplePattern],
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    let mut accumulated = vec![init.clone()];
    for pattern in patterns {
        // Each row already binds some of the pattern's variables, so the graph is asked
        // for the triples that agree with the row (through its subject, object or
        // predicate index) and not scanned whole once per pattern.
        let mut next = Vec::new();
        for row in &accumulated {
            match_with_bindings(ctx.active, pattern, row, &mut next);
        }
        accumulated = next;
    }
    Ok(accumulated)
}

fn eval_join(
    ctx: &Ctx,
    left: &GraphPattern,
    right: &GraphPattern,
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    let left_rows = eval_pattern(ctx, left, init)?;
    if is_plain(right) {
        // Each left row binds variables the right side shares, so the right side is
        // matched under the row (through the graph's indexes) and not over the whole
        // graph once and joined afterwards. A plain pattern has no filter or optional
        // whose scope the substituted bindings could change.
        let mut rows = Vec::new();
        for row in &left_rows {
            rows.extend(eval_pattern(ctx, right, row)?);
        }
        return Ok(rows);
    }
    let right_rows = eval_pattern(ctx, right, init)?;
    Ok(hash_join(&left_rows, &right_rows))
}

/// A pattern made only of triple patterns, joins and unions of them: the same answer
/// whether it is matched under a row's bindings or matched alone and joined with the row.
fn is_plain(pattern: &GraphPattern) -> bool {
    match pattern {
        GraphPattern::Bgp { .. } => true,
        GraphPattern::Join { left, right } | GraphPattern::Union { left, right } => {
            is_plain(left) && is_plain(right)
        }
        _ => false,
    }
}

fn eval_left_join(
    ctx: &Ctx,
    left: &GraphPattern,
    right: &GraphPattern,
    expression: Option<&Expression>,
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    let left_rows = eval_pattern(ctx, left, init)?;
    let plain = is_plain(right);
    // A plain right side is matched under each left row's bindings; any other is matched
    // once and merged with each row.
    let right_rows = if plain {
        Vec::new()
    } else {
        eval_pattern(ctx, right, init)?
    };
    let mut output = Vec::new();
    for left_row in &left_rows {
        let mut matched = false;
        let candidates: Vec<Solution> = if plain {
            eval_pattern(ctx, right, left_row)?
        } else {
            right_rows
                .iter()
                .filter_map(|right_row| merge(left_row, right_row))
                .collect()
        };
        for merged in candidates {
            if optional_match(ctx, expression, &merged)? {
                matched = true;
                output.push(merged);
            }
        }
        if !matched {
            output.push(left_row.clone());
        }
    }
    Ok(output)
}

fn optional_match(
    ctx: &Ctx,
    expression: Option<&Expression>,
    solution: &Solution,
) -> Result<bool, String> {
    match expression {
        Some(expression) => eval_filter(ctx, expression, solution),
        None => Ok(true),
    }
}

fn eval_filter_pattern(
    ctx: &Ctx,
    expression: &Expression,
    inner: &GraphPattern,
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    let rows = eval_pattern(ctx, inner, init)?;
    let mut output = Vec::with_capacity(rows.len());
    for row in rows {
        if eval_filter(ctx, expression, &row)? {
            output.push(row);
        }
    }
    Ok(output)
}

fn eval_union(
    ctx: &Ctx,
    left: &GraphPattern,
    right: &GraphPattern,
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    let mut left_rows = eval_pattern(ctx, left, init)?;
    let mut right_rows = eval_pattern(ctx, right, init)?;
    left_rows.append(&mut right_rows);
    Ok(left_rows)
}

fn eval_pattern_transform(
    ctx: &Ctx,
    pattern: &GraphPattern,
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    match pattern {
        GraphPattern::Graph { name, inner } => eval_graph(ctx, name, inner, init),
        GraphPattern::Extend {
            inner,
            variable,
            expression,
        } => eval_extend(ctx, inner, variable, expression, init),
        GraphPattern::Project { inner, variables } => eval_project(ctx, inner, variables, init),
        GraphPattern::Distinct { inner } => {
            let rows = eval_pattern(ctx, inner, init)?;
            Ok(dedup(rows))
        }
        GraphPattern::Reduced { inner } | GraphPattern::OrderBy { inner, .. } => {
            eval_pattern(ctx, inner, init)
        }
        GraphPattern::Slice {
            inner,
            start,
            length,
        } => eval_slice(ctx, inner, *start, *length, init),
        _ => Err("sh:sparql: invalid transform pattern dispatch".to_string()),
    }
}

fn eval_extend(
    ctx: &Ctx,
    inner: &GraphPattern,
    variable: &spargebra::term::Variable,
    expression: &Expression,
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    let name = variable.as_str();
    if super::is_protected_var(name) {
        return Err(format!(
            "sh:sparql: BIND/AS may not rebind the pre-bound variable ?{name}"
        ));
    }
    let rows = eval_pattern(ctx, inner, init)?;
    let mut output = Vec::with_capacity(rows.len());
    for mut row in rows {
        if let Some(value) = eval_term(ctx, expression, &row)? {
            row.insert(name.to_string(), value);
        }
        output.push(row);
    }
    Ok(output)
}

fn eval_project(
    ctx: &Ctx,
    inner: &GraphPattern,
    variables: &[spargebra::term::Variable],
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    let rows = eval_pattern(ctx, inner, init)?;
    let keep: Vec<&str> = variables.iter().map(|variable| variable.as_str()).collect();
    Ok(rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .filter(|(key, _)| keep.contains(&key.as_str()))
                .collect()
        })
        .collect())
}

fn eval_slice(
    ctx: &Ctx,
    inner: &GraphPattern,
    start: usize,
    length: Option<usize>,
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    let rows = eval_pattern(ctx, inner, init)?;
    let iter = rows.into_iter().skip(start);
    Ok(match length {
        Some(length) => iter.take(length).collect(),
        None => iter.collect(),
    })
}

fn eval_pattern_unsupported(pattern: &GraphPattern) -> Result<Vec<Solution>, String> {
    match pattern {
        GraphPattern::Minus { .. } => Err("sh:sparql: MINUS is not supported".to_string()),
        GraphPattern::Values { .. } => Err("sh:sparql: VALUES is not supported".to_string()),
        GraphPattern::Service { silent: true, .. } => Ok(Vec::new()),
        GraphPattern::Service { .. } => Err("sh:sparql: SERVICE is not supported".to_string()),
        _ => Err("sh:sparql: this SPARQL construct is not supported".to_string()),
    }
}

/// `GROUP BY` with `COUNT` aggregates (`COUNT(*)`, `COUNT(expr)`, either
/// `DISTINCT`). Every other aggregate function is rejected (`Err`), never
/// silently mis-evaluated. With no grouping variables an empty input still
/// yields one group, as SPARQL 1.1 §18.5 requires.
fn eval_group(
    ctx: &Ctx,
    inner: &GraphPattern,
    variables: &[spargebra::term::Variable],
    aggregates: &[(spargebra::term::Variable, AggregateExpression)],
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    let rows = eval_pattern(ctx, inner, init)?;
    let mut groups: Vec<(Vec<Option<Term>>, Vec<Solution>)> = Vec::new();
    for row in rows {
        let key: Vec<Option<Term>> = variables
            .iter()
            .map(|variable| row.get(variable.as_str()).cloned())
            .collect();
        match groups.iter_mut().find(|(existing, _)| *existing == key) {
            Some((_, members)) => members.push(row),
            None => groups.push((key, vec![row])),
        }
    }
    if groups.is_empty() && variables.is_empty() {
        groups.push((Vec::new(), Vec::new()));
    }
    let mut output = Vec::with_capacity(groups.len());
    for (key, members) in groups {
        let mut solution = Solution::new();
        for (variable, value) in variables.iter().zip(key) {
            if let Some(value) = value {
                solution.insert(variable.as_str().to_string(), value);
            }
        }
        for (variable, aggregate) in aggregates {
            let name = variable.as_str();
            if super::is_protected_var(name) {
                return Err(format!(
                    "sh:sparql: an aggregate may not rebind the pre-bound variable ?{name}"
                ));
            }
            let count = count_aggregate(ctx, aggregate, &members)?;
            solution.insert(name.to_string(), super::terms::int_term(count));
        }
        output.push(solution);
    }
    Ok(output)
}

fn count_aggregate(
    ctx: &Ctx,
    aggregate: &AggregateExpression,
    members: &[Solution],
) -> Result<usize, String> {
    match aggregate {
        AggregateExpression::CountSolutions { distinct: false } => Ok(members.len()),
        AggregateExpression::CountSolutions { distinct: true } => Ok(dedup(members.to_vec()).len()),
        AggregateExpression::FunctionCall {
            name: AggregateFunction::Count,
            expr,
            distinct,
        } => {
            let mut values: Vec<Term> = Vec::new();
            for member in members {
                if let Some(value) = eval_term(ctx, expr, member)? {
                    if !*distinct || !values.contains(&value) {
                        values.push(value);
                    }
                }
            }
            Ok(values.len())
        }
        AggregateExpression::FunctionCall { .. } => {
            Err("sh:sparql: only the COUNT aggregate is supported".to_string())
        }
    }
}

/// `GRAPH <name> { inner }` over the evaluator's one named shapes graph.
fn eval_graph(
    ctx: &Ctx,
    name: &NamedNodePattern,
    inner: &GraphPattern,
    init: &Solution,
) -> Result<Vec<Solution>, String> {
    let variable = match name {
        NamedNodePattern::NamedNode(node) => {
            return if Term::NamedNode(node.clone()) == *ctx.shapes_graph_term {
                eval_pattern(&ctx.with_active(ctx.shapes), inner, init)
            } else {
                Ok(Vec::new())
            };
        }
        NamedNodePattern::Variable(variable) => variable,
    };
    if let Some(bound) = init.get(variable.as_str()) {
        if bound != ctx.shapes_graph_term {
            return Ok(Vec::new());
        }
    }
    let rows = eval_pattern(&ctx.with_active(ctx.shapes), inner, init)?;
    Ok(rows
        .into_iter()
        .map(|mut row| {
            row.insert(variable.as_str().to_string(), ctx.shapes_graph_term.clone());
            row
        })
        .collect())
}

fn dedup(rows: Vec<Solution>) -> Vec<Solution> {
    let mut output: Vec<Solution> = Vec::with_capacity(rows.len());
    for row in rows {
        if !output.contains(&row) {
            output.push(row);
        }
    }
    output
}

/// The value a pattern position is fixed to under `row`: its constant, or its variable's
/// binding. `None` when the position is free.
fn fixed_term(pattern: &TermPattern, row: &Solution) -> Option<Term> {
    if let TermPattern::Variable(variable) = pattern {
        row.get(variable.as_str()).cloned()
    } else if let TermPattern::BlankNode(blank) = pattern {
        row.get(&format!("__bnode_{}", blank.as_str())).cloned()
    } else if let TermPattern::NamedNode(node) = pattern {
        Some(Term::NamedNode(node.clone()))
    } else if let TermPattern::Literal(literal) = pattern {
        Some(Term::Literal(literal.clone()))
    } else {
        None
    }
}

/// Extend `row` with every triple of `graph` that matches `pattern` under it, appending
/// each extended row to `output`. Equal to joining `row` with the pattern's matches over
/// the whole graph, at the cost of the triples the fixed positions select.
fn match_with_bindings(
    graph: &Graph,
    pattern: &TriplePattern,
    row: &Solution,
    output: &mut Vec<Solution>,
) {
    let subject = fixed_term(&pattern.subject, row);
    let object = fixed_term(&pattern.object, row);
    let predicate = match &pattern.predicate {
        NamedNodePattern::NamedNode(node) => Some(node.clone()),
        NamedNodePattern::Variable(variable) => match row.get(variable.as_str()) {
            Some(Term::NamedNode(node)) => Some(node.clone()),
            // A predicate variable bound to a non-IRI matches nothing.
            Some(_) => return,
            None => None,
        },
    };
    let subject_ref: Option<NamedOrBlankNodeRef> = match &subject {
        Some(Term::NamedNode(node)) => Some(node.as_ref().into()),
        Some(Term::BlankNode(blank)) => Some(blank.as_ref().into()),
        // A subject fixed to a literal matches nothing.
        Some(_) => return,
        None => None,
    };
    let mut consider = |triple: medulla_rdf::oxrdf::TripleRef| {
        let mut solution = row.clone();
        let subject: Term = match triple.subject {
            NamedOrBlankNodeRef::NamedNode(node) => Term::NamedNode(node.into_owned()),
            NamedOrBlankNodeRef::BlankNode(blank) => Term::BlankNode(blank.into_owned()),
        };
        if bind_term(&pattern.subject, &subject, &mut solution)
            && bind_pred(
                &pattern.predicate,
                triple.predicate.into_owned(),
                &mut solution,
            )
            && bind_term(&pattern.object, &triple.object.into_owned(), &mut solution)
        {
            output.push(solution);
        }
    };
    if let Some(subject) = subject_ref {
        graph.triples_for_subject(subject).for_each(&mut consider);
    } else if let Some(object) = &object {
        graph.triples_for_object(object).for_each(&mut consider);
    } else if let Some(predicate) = &predicate {
        graph
            .triples_for_predicate(predicate)
            .for_each(&mut consider);
    } else {
        graph.iter().for_each(&mut consider);
    }
}

fn bind_term(pattern: &TermPattern, actual: &Term, solution: &mut Solution) -> bool {
    if let TermPattern::Variable(variable) = pattern {
        bind_var(variable.as_str(), actual, solution)
    } else if let TermPattern::BlankNode(blank) = pattern {
        bind_var(&format!("__bnode_{}", blank.as_str()), actual, solution)
    } else {
        matches!(
            (pattern, actual),
            (TermPattern::NamedNode(node), Term::NamedNode(value)) if value == node
        ) || matches!(
            (pattern, actual),
            (TermPattern::Literal(literal), Term::Literal(value)) if value == literal
        )
    }
}

fn bind_pred(pattern: &NamedNodePattern, actual: NamedNode, solution: &mut Solution) -> bool {
    match pattern {
        NamedNodePattern::NamedNode(node) => &actual == node,
        NamedNodePattern::Variable(variable) => {
            bind_var(variable.as_str(), &Term::NamedNode(actual), solution)
        }
    }
}

fn bind_var(name: &str, actual: &Term, solution: &mut Solution) -> bool {
    match solution.get(name) {
        Some(existing) => existing == actual,
        None => {
            solution.insert(name.to_string(), actual.clone());
            true
        }
    }
}

fn merge(left: &Solution, right: &Solution) -> Option<Solution> {
    let mut output = left.clone();
    for (key, value) in right {
        match output.get(key) {
            Some(existing) if existing != value => return None,
            _ => {
                output.insert(key.clone(), value.clone());
            }
        }
    }
    Some(output)
}

fn hash_join(left: &[Solution], right: &[Solution]) -> Vec<Solution> {
    let mut output = Vec::new();
    for left_row in left {
        for right_row in right {
            if let Some(merged) = merge(left_row, right_row) {
                output.push(merged);
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use crate::validate_turtle;

    const SHAPES: &str = r#"
@prefix : <https://example.org/machine#> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
:TransitionShape a sh:NodeShape ;
    sh:targetSubjectsOf :fromState ;
    sh:sparql [
        sh:message "A transition leaves a terminal state." ;
        sh:select """
            PREFIX : <https://example.org/machine#>
            PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
            SELECT $this WHERE {
                $this :fromState ?state .
                { ?state a :TerminalState . }
                UNION { ?state a ?kind . ?kind rdfs:subClassOf :TerminalState . }
            }
        """
    ] ;
    sh:sparql [
        sh:message "The two states of a transition do not belong to one machine." ;
        sh:select """
            PREFIX : <https://example.org/machine#>
            SELECT $this WHERE {
                $this :fromState ?from ; :toState ?to .
                OPTIONAL { ?machine :hasState ?from . ?machine :hasState ?to . }
                FILTER (!BOUND(?machine))
            }
        """
    ] .
"#;

    const DATA: &str = r#"
@prefix : <https://example.org/machine#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
:Done rdfs:subClassOf :TerminalState .
:m1 :hasState :a, :b, :done .
:m2 :hasState :c .
:a a :Open . :b a :Open . :c a :Open . :done a :Done .
:ok :fromState :a ; :toState :b .
:leaves :fromState :done ; :toState :a .
:crosses :fromState :b ; :toState :c .
"#;

    // spec: MEDULLA-DURABLE-KERNEL-R064.1
    #[test]
    fn indexed_matching_reports_what_a_full_scan_reports() {
        let report = validate_turtle(SHAPES, DATA).expect("the fixture parses");
        let mut found: Vec<(String, String)> = report
            .results
            .iter()
            .map(|result| {
                (
                    result.focus_node.clone(),
                    result.message.clone().unwrap_or_default(),
                )
            })
            .collect();
        found.sort();
        assert_eq!(
            found,
            vec![
                (
                    "<https://example.org/machine#crosses>".to_string(),
                    "The two states of a transition do not belong to one machine.".to_string()
                ),
                (
                    "<https://example.org/machine#leaves>".to_string(),
                    "A transition leaves a terminal state.".to_string()
                ),
            ],
            "exactly the transition that leaves a terminal state and the one that crosses machines"
        );
        assert!(!report.conforms);
    }
}
