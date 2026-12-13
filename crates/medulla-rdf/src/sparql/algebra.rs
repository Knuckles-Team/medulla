use super::*;

pub(super) fn collect_vars(p: &GraphPattern) -> Vec<String> {
    let mut vs = Vec::new();
    p.on_in_scope_variable(|v| {
        let n = v.as_str().to_string();
        if !vs.contains(&n) {
            vs.push(n);
        }
    });
    vs
}

/// The first coded refusal of a literal `cat:relevance` / `cat:rankComponents` search
/// text (MEDULLA-UNIFIED-DATA-PLANE-R764.4): a coded refusal ends the query even when
/// the query has no solution, and the per-solution check of `eval_catalog_function`
/// never runs then. A text that is not a literal stays with the per-solution check.
pub(super) fn catalog_text_refusal(p: &GraphPattern) -> Option<String> {
    fn expression_refusal(e: &Expression) -> Option<String> {
        use medulla_catalog_source_types::catalog_relevance as cr;
        match e {
            Expression::FunctionCall(f, args) => {
                let mut refusal = None;
                if let Function::Custom(iri) = f {
                    if iri.as_str() == cr::CAT_RELEVANCE_IRI
                        || iri.as_str() == cr::CAT_RANK_COMPONENTS_IRI
                    {
                        if let Some(Expression::Literal(text)) = args.get(1) {
                            refusal = cr::validate_query(text.value()).err();
                        }
                    }
                }
                refusal.or_else(|| args.iter().find_map(expression_refusal))
            }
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
            | Expression::Divide(a, b) => expression_refusal(a).or_else(|| expression_refusal(b)),
            Expression::In(first, rest) => std::iter::once(&**first)
                .chain(rest.iter())
                .find_map(expression_refusal),
            Expression::UnaryPlus(inner)
            | Expression::UnaryMinus(inner)
            | Expression::Not(inner) => expression_refusal(inner),
            Expression::If(a, b, c) => [&**a, &**b, &**c].into_iter().find_map(expression_refusal),
            Expression::Coalesce(alternatives) => {
                alternatives.iter().find_map(|e| expression_refusal(e))
            }
            Expression::Exists(inner) => catalog_text_refusal(inner),
            Expression::NamedNode(_)
            | Expression::Literal(_)
            | Expression::Variable(_)
            | Expression::Bound(_) => None,
        }
    }
    match p {
        GraphPattern::Bgp { .. } | GraphPattern::Path { .. } | GraphPattern::Values { .. } => None,
        GraphPattern::Filter { expr, inner } => {
            expression_refusal(expr).or_else(|| catalog_text_refusal(inner))
        }
        GraphPattern::Join { left, right }
        | GraphPattern::Union { left, right }
        | GraphPattern::Minus { left, right } => {
            catalog_text_refusal(left).or_else(|| catalog_text_refusal(right))
        }
        GraphPattern::LeftJoin {
            left,
            right,
            expression,
        } => catalog_text_refusal(left)
            .or_else(|| catalog_text_refusal(right))
            .or_else(|| expression.as_ref().and_then(expression_refusal)),
        GraphPattern::Extend {
            inner, expression, ..
        } => catalog_text_refusal(inner).or_else(|| expression_refusal(expression)),
        GraphPattern::OrderBy { inner, expression } => catalog_text_refusal(inner).or_else(|| {
            expression.iter().find_map(|ordered| match ordered {
                OrderExpression::Asc(e) | OrderExpression::Desc(e) => expression_refusal(e),
            })
        }),
        GraphPattern::Group {
            inner, aggregates, ..
        } => catalog_text_refusal(inner).or_else(|| {
            aggregates
                .iter()
                .find_map(|(_, aggregate)| match aggregate {
                    AggregateExpression::FunctionCall { expr, .. } => expression_refusal(expr),
                    AggregateExpression::CountSolutions { .. } => None,
                })
        }),
        GraphPattern::Project { inner, .. }
        | GraphPattern::Graph { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Slice { inner, .. }
        | GraphPattern::Service { inner, .. } => catalog_text_refusal(inner),
    }
}

/// The algebra walker.
pub(super) fn eval_pattern(ctx: &Ctx, p: &GraphPattern) -> Result<Vec<Solution>, String> {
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
pub(super) fn eval_pattern_filter(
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
pub(super) fn eval_pattern_join(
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
pub(super) fn eval_pattern_left_join(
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
pub(super) fn eval_pattern_union(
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
pub(super) fn eval_pattern_project(
    ctx: &Ctx,
    inner: &GraphPattern,
    variables: &[Variable],
) -> Result<Vec<Solution>, String> {
    Ok(project_solutions(eval_pattern(ctx, inner)?, variables))
}

pub(super) fn project_solutions(rows: Vec<Solution>, variables: &[Variable]) -> Vec<Solution> {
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
pub(super) fn eval_pattern_group(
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
pub(super) fn eval_pattern_extend(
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
pub(super) fn eval_pattern_graph(
    ctx: &Ctx,
    name: &NamedNodePattern,
    inner: &GraphPattern,
) -> Result<Vec<Solution>, String> {
    match name {
        NamedNodePattern::NamedNode(n) => match ctx.ds.named_view(n.as_str()) {
            Some(v) => eval_pattern(&ctx.with_active(v), inner),
            None => Ok(Vec::new()),
        },
        NamedNodePattern::Variable(v) => eval_pattern_graph_var(ctx, v, inner),
    }
}

/// The `GRAPH ?g { … }` arm of [`eval_pattern_graph`]: union the inner pattern over
/// every named graph, binding `?g` to each graph's IRI.
pub(super) fn eval_pattern_graph_var(
    ctx: &Ctx,
    v: &Variable,
    inner: &GraphPattern,
) -> Result<Vec<Solution>, String> {
    let mut out = Vec::new();
    for (gname, gview) in &ctx.ds.named {
        let binding = Binding::iri(gname.as_str());
        for mut s in eval_pattern(&ctx.with_active(gview), inner)? {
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
pub(super) fn eval_pattern_distinct(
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
pub(super) fn eval_pattern_slice(
    ctx: &Ctx,
    inner: &GraphPattern,
    start: usize,
    length: Option<usize>,
) -> Result<Vec<Solution>, String> {
    let all = match (start, length) {
        (0, Some(limit)) => service::eval_limited(ctx, inner, limit)?,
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
pub(super) fn eval_pattern_minus(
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
pub(super) fn eval_pattern_order_by(
    ctx: &Ctx,
    inner: &GraphPattern,
    expression: &[OrderExpression],
) -> Result<Vec<Solution>, String> {
    let mut sols = eval_pattern(ctx, inner)?;
    sort_solutions(ctx, &mut sols, expression);
    Ok(sols)
}

/// Stable-sort solutions by an `ORDER BY` comparator list (CONCEPT:MEDULLA-KG.ontology.order-by-values-exists). Each
/// `OrderExpression` is Asc/Desc over an expression; solutions compare on the first
/// expression that distinguishes them (numeric when both sides parse as numbers, else
/// lexical). An UNBOUND/error value sorts FIRST in ascending order (SPARQL orders the
/// unbound below every bound value), and Desc simply reverses that comparator.
pub(super) fn sort_solutions(ctx: &Ctx, sols: &mut [Solution], order: &[OrderExpression]) {
    sols.sort_by(|a, b| {
        for oe in order {
            let (expr, desc) = match oe {
                OrderExpression::Asc(e) => (e, false),
                OrderExpression::Desc(e) => (e, true),
            };
            let ord = cmp_binding(&eval_term(ctx, expr, a), &eval_term(ctx, expr, b));
            let ord = if desc { ord.reverse() } else { ord };
            if ord != std::cmp::Ordering::Equal {
                return ord;
            }
        }
        std::cmp::Ordering::Equal
    });
}

/// The SPARQL `ORDER BY` term-type precedence rank (CONCEPT:MEDULLA-KG.ontology.completing-medulla-order-by). The spec fixes a
/// total order ACROSS term kinds — an unbound value sorts before any bound value, then
/// blank nodes, then IRIs, then literals — and only compares *values* within the same
/// kind. Prior to MEDULLA-135 the comparator ignored the kind and compared every bound value
/// by its lexical string, so a query ordering over MIXED IRI/literal (or blank/IRI)
/// columns came back in the wrong group order. Ranks: unbound(0) < blank(1) < IRI(2) <
/// literal(3).
pub(super) fn order_rank(b: &Option<Binding>) -> u8 {
    match b {
        None => 0,
        Some(Binding::Blank(_)) => 1,
        Some(Binding::Iri(_)) => 2,
        Some(Binding::Literal(_)) => 3,
        Some(Binding::Triple(_)) => 4,
    }
}

/// Compare two (possibly unbound) `ORDER BY` values under the full SPARQL term ordering
/// (CONCEPT:MEDULLA-KG.ontology.completing-medulla-order-by, completing the MEDULLA-125 ORDER BY arm). Terms first order by KIND
/// ([`order_rank`]: unbound < blank node < IRI < literal); only within the SAME kind do
/// values compare: blank nodes and IRIs by their text, and literals by value when their
/// kinds are comparable (numbers numerically, strings by code point, booleans, dateTime)
/// and otherwise by datatype, then lexical form, then language tag.
pub(super) fn cmp_binding(a: &Option<Binding>, b: &Option<Binding>) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    // Cross-kind: the type precedence decides it outright.
    let (ra, rb) = (order_rank(a), order_rank(b));
    if ra != rb {
        return ra.cmp(&rb);
    }
    match (a, b) {
        (Some(Binding::Literal(x)), Some(Binding::Literal(y))) => literal_compare(x, y)
            .unwrap_or_else(|| {
                (&x.datatype, &x.lexical, &x.language).cmp(&(&y.datatype, &y.lexical, &y.language))
            }),
        (Some(x), Some(y)) => x.to_ntriples().cmp(&y.to_ntriples()),
        _ => Ordering::Equal,
    }
}

/// Turn an inline `VALUES` table into solutions (CONCEPT:MEDULLA-KG.ontology.order-by-values-exists): one solution per row,
/// binding each variable to its ground term; an `UNDEF` cell (`None`) leaves that
/// variable unbound in that row.
pub(super) fn values_solutions(
    variables: &[Variable],
    bindings: &[Vec<Option<GroundTerm>>],
) -> Vec<Solution> {
    bindings
        .iter()
        .map(|row| {
            let mut sol = Solution::new();
            for (var, cell) in variables.iter().zip(row) {
                if let Some(gt) = cell {
                    sol.insert(var.as_str().to_string(), ground_term_binding(gt));
                }
            }
            sol
        })
        .collect()
}

/// A `VALUES` ground term → a solution binding (CONCEPT:MEDULLA-KG.ontology.order-by-values-exists): an IRI becomes an
/// `Iri`, a literal keeps its datatype and language tag, and a quoted triple its three terms.
pub(super) fn ground_term_binding(gt: &GroundTerm) -> Binding {
    match gt {
        GroundTerm::NamedNode(n) => Binding::iri(n.as_str()),
        GroundTerm::Literal(l) => Binding::from_query_literal(l),
        GroundTerm::Triple(t) => Binding::Triple(Box::new([
            Binding::iri(t.subject.as_str()),
            Binding::iri(t.predicate.as_str()),
            ground_term_binding(&t.object),
        ])),
    }
}

/// SPARQL MINUS compatibility (CONCEPT:MEDULLA-KG.ontology.minus): `l` and `r` are compatible iff they
/// agree on every variable bound in BOTH and share at least one such variable. A right
/// solution with a disjoint domain returns `false`, so it never removes a left solution.
pub(super) fn minus_compatible(l: &Solution, r: &Solution) -> bool {
    let mut shared = false;
    for (k, v) in l {
        if let Some(rv) = r.get(k) {
            shared = true;
            if rv != v {
                return false;
            }
        }
    }
    shared
}

pub(super) fn canonical_solution(s: &Solution) -> String {
    let mut kv: Vec<_> = s
        .iter()
        .map(|(k, v)| (k.clone(), v.to_ntriples()))
        .collect();
    kv.sort();
    format!("{kv:?}")
}
