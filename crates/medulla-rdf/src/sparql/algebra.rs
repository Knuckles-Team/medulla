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
            Expression::Coalesce(alternatives) => alternatives.iter().find_map(expression_refusal),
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
