//! The evaluation over lists, as the reference of [`super::super::flow`].

use super::super::*;
use super::{eval_path, matches};

/// The algebra walker.
pub(in crate::sparql) fn eval_pattern(
    ctx: &Ctx,
    p: &GraphPattern,
) -> Result<Vec<Solution>, String> {
    // Each arm below delegates to a same-named `eval_pattern_*` helper that owns that
    // operator's logic; this keeps the dispatcher itself a flat, low-complexity match
    // over every `GraphPattern` variant present in this build (the `Lateral` node is
    // gated behind spargebra's `sep-0006` feature, which we do not enable — no
    // catch-all needed).
    match p {
        GraphPattern::Bgp { patterns } => Ok(eval_bgp(ctx, patterns)),
        GraphPattern::Path {
            subject,
            path,
            object,
        } => eval_path(ctx, subject, path, object),
        GraphPattern::Filter { expr, inner } => eval_pattern_filter(ctx, expr, inner),
        GraphPattern::Join { left, right } => eval_pattern_join(ctx, left, right),
        GraphPattern::LeftJoin {
            left,
            right,
            expression,
        } => eval_pattern_left_join(ctx, left, right, expression.as_ref()),
        GraphPattern::Union { left, right } => eval_pattern_union(ctx, left, right),
        GraphPattern::Project { inner, variables } => eval_pattern_project(ctx, inner, variables),
        GraphPattern::Group {
            inner,
            variables,
            aggregates,
        } => eval_pattern_group(ctx, inner, variables, aggregates),
        GraphPattern::Extend {
            inner,
            variable,
            expression,
        } => eval_pattern_extend(ctx, inner, variable, expression),
        GraphPattern::Graph { name, inner } => eval_pattern_graph(ctx, name, inner),
        GraphPattern::Distinct { inner } => eval_pattern_distinct(ctx, inner),
        GraphPattern::Reduced { inner } => eval_pattern(ctx, inner),
        GraphPattern::Slice {
            inner,
            start,
            length,
        } => eval_pattern_slice(ctx, inner, *start, *length),
        GraphPattern::Minus { left, right } => eval_pattern_minus(ctx, left, right),
        GraphPattern::OrderBy { inner, expression } => {
            eval_pattern_order_by(ctx, inner, expression)
        }
        GraphPattern::Values {
            variables,
            bindings,
        } => Ok(values_solutions(variables, bindings)),
        GraphPattern::Service {
            name,
            inner,
            silent,
        } => ServiceCall {
            name,
            pattern: inner,
            silent: *silent,
        }
        .eval(ctx),
    }
}

/// FILTER: keep only the inner solutions for which `expr` evaluates truthy.
pub(in crate::sparql) fn eval_pattern_filter(
    ctx: &Ctx,
    expr: &Expression,
    inner: &GraphPattern,
) -> Result<Vec<Solution>, String> {
    let inner_sols = match ServiceCall::of(inner) {
        Some(call) => call.eval_filtered(ctx, expr)?,
        None => eval_pattern(ctx, inner)?,
    };
    Ok(inner_sols
        .into_iter()
        .filter(|s| eval_filter(ctx, expr, s))
        .collect())
}

/// JOIN: inner (hash) join of the two sides' solutions.
pub(in crate::sparql) fn eval_pattern_join(
    ctx: &Ctx,
    left: &GraphPattern,
    right: &GraphPattern,
) -> Result<Vec<Solution>, String> {
    let l = eval_pattern(ctx, left)?;
    if let Some(call) = ServiceCall::of(right) {
        return call.eval_bind_join(ctx, &l);
    }
    let r = eval_pattern(ctx, right)?;
    Ok(hash_join(&l, &r))
}

/// OPTIONAL: keep every left solution; extend with a compatible right (passing the
/// optional FILTER) where one exists.
pub(in crate::sparql) fn eval_pattern_left_join(
    ctx: &Ctx,
    left: &GraphPattern,
    right: &GraphPattern,
    expression: Option<&Expression>,
) -> Result<Vec<Solution>, String> {
    let l = eval_pattern(ctx, left)?;
    let r = eval_pattern(ctx, right)?;
    Ok(left_join(ctx, &l, &r, expression))
}

/// UNION: the concatenation of both sides' solutions.
pub(in crate::sparql) fn eval_pattern_union(
    ctx: &Ctx,
    left: &GraphPattern,
    right: &GraphPattern,
) -> Result<Vec<Solution>, String> {
    let mut l = eval_pattern(ctx, left)?;
    let mut r = eval_pattern(ctx, right)?;
    l.append(&mut r);
    Ok(l)
}

/// Sub-SELECT (CONCEPT:MEDULLA-KG.ontology.sub-select): evaluate the inner pattern, then RESTRICT each
/// solution to the projected `variables` so inner-only bindings can't leak out and
/// corrupt an outer join. Top-level SELECT output is unchanged — the result columns
/// already derive from the projected set — so this is a pure correctness fix that
/// makes a nested `{ SELECT … }` join on its projected vars only.
pub(in crate::sparql) fn eval_pattern_project(
    ctx: &Ctx,
    inner: &GraphPattern,
    variables: &[Variable],
) -> Result<Vec<Solution>, String> {
    Ok(project_solutions(eval_pattern(ctx, inner)?, variables))
}

pub(in crate::sparql) fn project_solutions(
    rows: Vec<Solution>,
    variables: &[Variable],
) -> Vec<Solution> {
    let projected: std::collections::HashSet<&str> = variables.iter().map(|v| v.as_str()).collect();
    rows.into_iter()
        .map(|s| {
            s.into_iter()
                .filter(|(k, _)| projected.contains(k.as_str()))
                .collect()
        })
        .collect()
}

/// GROUP BY + aggregates (CONCEPT:MEDULLA-KG.query.sparql-completeness). `Group` produces one solution per
/// group binding the GROUP BY vars + the aggregate-result vars; the wrapping
/// `Extend` (below) re-binds those to the projected names. With no GROUP BY var
/// the whole result is one group (`SELECT (COUNT(*) AS ?n) …`).
pub(in crate::sparql) fn eval_pattern_group(
    ctx: &Ctx,
    inner: &GraphPattern,
    variables: &[Variable],
    aggregates: &[(Variable, AggregateExpression)],
) -> Result<Vec<Solution>, String> {
    let rows = eval_pattern(ctx, inner)?;
    Ok(eval_group(ctx, rows, variables, aggregates))
}

/// BIND / the aggregate-projection rename. `Extend` binds `variable` to the value of
/// `expression` in each solution. We evaluate the (already-aggregated or scalar)
/// expression and bind it; an unevaluable expression leaves it unbound (SPARQL: an
/// error in Extend yields no binding for that var).
pub(in crate::sparql) fn eval_pattern_extend(
    ctx: &Ctx,
    inner: &GraphPattern,
    variable: &Variable,
    expression: &Expression,
) -> Result<Vec<Solution>, String> {
    let rows = eval_pattern(ctx, inner)?;
    Ok(rows
        .into_iter()
        .map(|mut s| {
            if let Some(val) = eval_term(ctx, expression, &s) {
                s.insert(variable.as_str().to_string(), val);
            }
            s
        })
        .collect())
}

/// GRAPH … { … } — true named-graph scoping (CONCEPT:MEDULLA-KG.query.named-graph-support). A constant graph
/// IRI re-scopes evaluation to THAT named graph (empty if it is not in the dataset). A
/// variable `?g` ranges over EVERY named graph, evaluating the inner pattern against
/// each and binding `?g` to its IRI (the union).
pub(in crate::sparql) fn eval_pattern_graph(
    ctx: &Ctx,
    name: &NamedNodePattern,
    inner: &GraphPattern,
) -> Result<Vec<Solution>, String> {
    match name {
        NamedNodePattern::NamedNode(n) => match ctx.ds.named_graph(n.as_str()) {
            Some(v) => eval_pattern(&ctx.with_active(v), inner),
            None => Ok(Vec::new()),
        },
        NamedNodePattern::Variable(v) => eval_pattern_graph_var(ctx, v, inner),
    }
}

/// The `GRAPH ?g { … }` arm of [`eval_pattern_graph`]: union the inner pattern over
/// every named graph, binding `?g` to each graph's IRI.
pub(in crate::sparql) fn eval_pattern_graph_var(
    ctx: &Ctx,
    v: &Variable,
    inner: &GraphPattern,
) -> Result<Vec<Solution>, String> {
    let mut out = Vec::new();
    for (gname, gview) in &ctx.ds.named {
        let binding = Binding::iri(gname.as_str());
        for mut s in eval_pattern(&ctx.with_active(*gview), inner)? {
            match s.get(v.as_str()) {
                Some(existing) if *existing != binding => continue,
                _ => {
                    s.insert(v.as_str().to_string(), binding.clone());
                }
            }
            out.push(s);
        }
    }
    Ok(out)
}

/// DISTINCT: drop solutions whose canonical form has already been seen.
pub(in crate::sparql) fn eval_pattern_distinct(
    ctx: &Ctx,
    inner: &GraphPattern,
) -> Result<Vec<Solution>, String> {
    let mut seen = std::collections::HashSet::new();
    Ok(eval_pattern(ctx, inner)?
        .into_iter()
        .filter(|s| seen.insert(canonical_solution(s)))
        .collect())
}

/// LIMIT/OFFSET: slice the inner solutions to `[start, start + length)`.
pub(in crate::sparql) fn eval_pattern_slice(
    ctx: &Ctx,
    inner: &GraphPattern,
    start: usize,
    length: Option<usize>,
) -> Result<Vec<Solution>, String> {
    let all = match (start, length) {
        (0, Some(limit)) => eval_pattern(ctx, inner)?.into_iter().take(limit).collect(),
        _ => eval_pattern(ctx, inner)?,
    };
    let end = length.map(|l| start + l).unwrap_or(all.len());
    Ok(all
        .into_iter()
        .skip(start)
        .take(end.saturating_sub(start))
        .collect())
}

/// MINUS (CONCEPT:MEDULLA-KG.ontology.minus): set-difference. Keep each LEFT solution that is NOT
/// compatible with ANY right solution. SPARQL MINUS compatibility is agreement on
/// the SHARED bound variables; a left solution whose domain is DISJOINT from a
/// right solution is NOT removed by it (so a right pattern sharing no variable
/// never deletes anything).
pub(in crate::sparql) fn eval_pattern_minus(
    ctx: &Ctx,
    left: &GraphPattern,
    right: &GraphPattern,
) -> Result<Vec<Solution>, String> {
    let l = eval_pattern(ctx, left)?;
    let r = eval_pattern(ctx, right)?;
    Ok(l.into_iter()
        .filter(|ls| !r.iter().any(|rs| minus_compatible(ls, rs)))
        .collect())
}

/// ORDER BY (CONCEPT:MEDULLA-KG.ontology.order-by-values-exists): a CORRECTNESS fix — the evaluator previously hit the
/// catch-all and errored, so ordered queries never returned in order. Evaluate the
/// inner pattern, then STABLE-sort its solutions by the `OrderExpression` list.
pub(in crate::sparql) fn eval_pattern_order_by(
    ctx: &Ctx,
    inner: &GraphPattern,
    expression: &[OrderExpression],
) -> Result<Vec<Solution>, String> {
    let mut sols = eval_pattern(ctx, inner)?;
    sort_solutions(ctx, &mut sols, expression);
    Ok(sols)
}

pub(in crate::sparql) fn eval_bgp(ctx: &Ctx, patterns: &[TriplePattern]) -> Vec<Solution> {
    let mut acc: Vec<Solution> = vec![Solution::new()];
    for tp in patterns {
        acc = hash_join(&acc, &matches(ctx, tp));
        if acc.is_empty() {
            break;
        }
    }
    acc
}

/// The solutions of the right side by what they bind to the variables that every solution of
/// both sides binds. Solutions that differ there cannot merge, so a left solution is compared
/// with its candidates only, and they come in the order of the right side. Without such a
/// variable every right solution is a candidate.
struct Candidates<'s> {
    shared: Vec<&'s str>,
    right: &'s [Solution],
    by_value: std::collections::HashMap<Vec<&'s Binding>, Vec<&'s Solution>>,
}

impl<'s> Candidates<'s> {
    fn of(left: &[Solution], right: &'s [Solution]) -> Self {
        let shared: Vec<&str> = match (left.first(), right.first()) {
            (Some(_), Some(first)) => first
                .keys()
                .filter(|name| left.iter().chain(right).all(|s| s.contains_key(*name)))
                .map(String::as_str)
                .collect(),
            _ => Vec::new(),
        };
        let mut by_value = std::collections::HashMap::<_, Vec<_>>::new();
        if !shared.is_empty() {
            for solution in right {
                let values = shared
                    .iter()
                    .filter_map(|name| solution.get(*name))
                    .collect();
                by_value.entry(values).or_default().push(solution);
            }
        }
        Self {
            shared,
            right,
            by_value,
        }
    }

    fn merged<'a>(&'a self, left: &'a Solution) -> impl Iterator<Item = Solution> + 'a {
        let (every, some) = if self.shared.is_empty() {
            (self.right, None)
        } else {
            let values: Vec<_> = self
                .shared
                .iter()
                .filter_map(|name| left.get(*name))
                .collect();
            (&[][..], self.by_value.get(&values))
        };
        every
            .iter()
            .chain(some.into_iter().flatten().copied())
            .filter_map(move |right| merge(left, right))
    }
}

pub(in crate::sparql) fn hash_join(l: &[Solution], r: &[Solution]) -> Vec<Solution> {
    let candidates = Candidates::of(l, r);
    l.iter().flat_map(|a| candidates.merged(a)).collect()
}

pub(in crate::sparql) fn left_join(
    ctx: &Ctx,
    l: &[Solution],
    r: &[Solution],
    filter: Option<&Expression>,
) -> Vec<Solution> {
    let mut out = Vec::new();
    let candidates = Candidates::of(l, r);
    for a in l {
        let mut matched = false;
        for m in candidates.merged(a) {
            if filter.map(|e| eval_filter(ctx, e, &m)).unwrap_or(true) {
                out.push(m);
                matched = true;
            }
        }
        if !matched {
            out.push(a.clone()); // OPTIONAL: keep the un-extended left solution
        }
    }
    out
}

/// Evaluate `GROUP BY group_vars` + the `aggregates` over `rows`. Returns one
/// solution per distinct group-key, binding each group-by var to its value AND each
/// aggregate-result var (the internal name spargebra assigns) to the computed scalar.
/// The wrapping `Extend` re-binds those internal vars to the user's projected names.
/// An aggregate without GROUP BY yields exactly one solution even when `rows` is
/// empty (SPARQL 1.1: `COUNT` over an empty graph answers 0, never no row).
pub(in crate::sparql) fn eval_group(
    ctx: &Ctx,
    rows: Vec<Solution>,
    group_vars: &[spargebra::term::Variable],
    aggregates: &[(spargebra::term::Variable, AggregateExpression)],
) -> Vec<Solution> {
    use std::collections::BTreeMap;

    // Bucket rows by the tuple of group-by values (a stable string key keeps the
    // result deterministic). With no GROUP BY var, ALL rows fall in one "" group.
    let mut groups: BTreeMap<String, Vec<Solution>> = BTreeMap::new();
    for row in rows {
        let key = group_vars
            .iter()
            .map(|v| {
                row.get(v.as_str())
                    .map(Binding::to_ntriples)
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join("\u{1f}");
        groups.entry(key).or_default().push(row);
    }
    // SPARQL 1.1: an aggregate without GROUP BY has exactly one group even when
    // no row matches — `SELECT (COUNT(*) AS ?n)` over an empty graph answers one
    // solution with n = 0, never zero rows.
    if groups.is_empty() && group_vars.is_empty() {
        groups.insert(String::new(), Vec::new());
    }

    let mut out = Vec::new();
    for (_key, members) in groups {
        let mut sol = Solution::new();
        // Carry the group-by var values (taken from the first member of the group).
        if let Some(first) = members.first() {
            for gv in group_vars {
                if let Some(b) = first.get(gv.as_str()) {
                    sol.insert(gv.as_str().to_string(), b.clone());
                }
            }
        }
        // Compute each aggregate over the group's members.
        for (out_var, agg) in aggregates {
            if let Some(value) = compute_aggregate(ctx, agg, &members) {
                sol.insert(out_var.as_str().to_string(), value);
            }
        }
        out.push(sol);
    }
    out
}

/// Compute ONE aggregate over a group's member solutions, returning its typed term. An
/// aggregate with no value (`MIN` of nothing, an unsupported custom aggregate) is unbound.
pub(in crate::sparql) fn compute_aggregate(
    ctx: &Ctx,
    agg: &AggregateExpression,
    members: &[Solution],
) -> Option<Binding> {
    match agg {
        // COUNT(*) — count solutions (DISTINCT counts distinct whole solutions).
        AggregateExpression::CountSolutions { distinct } => {
            let n = if *distinct {
                let mut seen = std::collections::HashSet::new();
                members
                    .iter()
                    .filter(|s| seen.insert(canonical_solution(s)))
                    .count()
            } else {
                members.len()
            };
            Some(Binding::integer(n as i64))
        }
        AggregateExpression::FunctionCall {
            name,
            expr,
            distinct,
        } => {
            // The per-row terms of the aggregated expression (skipping unbound rows).
            let mut vals: Vec<Binding> = members
                .iter()
                .filter_map(|s| eval_term(ctx, expr, s))
                .collect();
            if *distinct {
                let mut seen = std::collections::HashSet::new();
                vals.retain(|v| seen.insert(v.to_ntriples()));
            }
            agg_over(name, &vals)
        }
    }
}

/// Apply an aggregate function to the already-collected per-row terms.
pub(in crate::sparql) fn agg_over(func: &AggregateFunction, vals: &[Binding]) -> Option<Binding> {
    let nums: Vec<Numeric> = vals.iter().filter_map(Binding::numeric).collect();
    match func {
        AggregateFunction::Count => Some(Binding::integer(vals.len() as i64)),
        AggregateFunction::Sum => Some(agg_sum(&nums).into_binding()),
        AggregateFunction::Avg => Some(agg_avg(&nums).into_binding()),
        AggregateFunction::Min => agg_extreme(vals, Extreme::Min),
        AggregateFunction::Max => agg_extreme(vals, Extreme::Max),
        AggregateFunction::GroupConcat { separator } => {
            let texts: Vec<String> = vals.iter().filter_map(Binding::str_value).collect();
            Some(Binding::string(
                texts.join(separator.as_deref().unwrap_or(" ")),
            ))
        }
        AggregateFunction::Sample => vals.first().cloned(),
        AggregateFunction::Custom(_) => None,
    }
}

/// SUM over the numeric values under type promotion; `0` (an integer) when there are none.
pub(in crate::sparql) fn agg_sum(nums: &[Numeric]) -> Numeric {
    nums.iter().fold(Numeric::Integer(0), |acc, n| {
        acc.arith(ArithOp::Add, *n).unwrap_or(acc)
    })
}

/// AVG over the numeric values: the sum divided by the count; `0` when there are none.
pub(in crate::sparql) fn agg_avg(nums: &[Numeric]) -> Numeric {
    if nums.is_empty() {
        return Numeric::Integer(0);
    }
    agg_sum(nums)
        .arith(ArithOp::Div, Numeric::Integer(nums.len() as i64))
        .unwrap_or(Numeric::Integer(0))
}

/// MIN/MAX under the SPARQL term ordering (the one `ORDER BY` uses).
pub(in crate::sparql) fn agg_extreme(vals: &[Binding], end: Extreme) -> Option<Binding> {
    vals.iter().cloned().reduce(|best, next| {
        let order = cmp_binding(&Some(next.clone()), &Some(best.clone()));
        match (end, order) {
            (Extreme::Min, std::cmp::Ordering::Less)
            | (Extreme::Max, std::cmp::Ordering::Greater) => next,
            _ => best,
        }
    })
}
