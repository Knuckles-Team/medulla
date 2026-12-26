use super::budget::{text_bytes, Share};
use super::*;

// ── GROUP BY + aggregates (CONCEPT:MEDULLA-KG.query.sparql-completeness) ────────────────────────────────────

/// `GROUP BY` with its aggregates: one solution for each distinct key, with the variables of the
/// key and the variables spargebra gives to the aggregates. Without `GROUP BY` there is one group,
/// also when nothing matched (SPARQL 1.1: `COUNT` over an empty graph answers 0). A solution leaves
/// its mark in the aggregates and is not held.
pub(super) struct Groups<'q, 'b> {
    variables: &'q [Variable],
    aggregates: &'q [(Variable, AggregateExpression)],
    /// By the text of the key, which gives the groups a fixed order.
    groups: std::collections::BTreeMap<String, (Solution, Vec<Aggregate>)>,
    share: Share<'b>,
}

impl<'q, 'b> Groups<'q, 'b> {
    pub(super) fn of(
        ctx: &Ctx<'b>,
        variables: &'q [Variable],
        aggregates: &'q [(Variable, AggregateExpression)],
    ) -> Self {
        let mut groups = std::collections::BTreeMap::new();
        if variables.is_empty() {
            let states = aggregates.iter().map(|(_, agg)| Aggregate::of(agg));
            groups.insert(String::new(), (Solution::new(), states.collect()));
        }
        Self {
            variables,
            aggregates,
            groups,
            share: ctx.budget.share("GROUP BY"),
        }
    }

    pub(super) fn add(&mut self, ctx: &Ctx, solution: &Solution) -> Result<(), String> {
        let key = self
            .variables
            .iter()
            .map(|v| {
                let term = solution.get(v.as_str());
                term.map(Binding::to_ntriples).unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join("\u{1f}");
        if !self.groups.contains_key(&key) {
            let named: Solution = self
                .variables
                .iter()
                .filter_map(|v| solution.get_key_value(v.as_str()))
                .map(|(name, term)| (name.clone(), term.clone()))
                .collect();
            let states: Vec<_> = self
                .aggregates
                .iter()
                .map(|(_, agg)| Aggregate::of(agg))
                .collect();
            let own = std::mem::size_of_val(states.as_slice()) + text_bytes(&key) + 48;
            self.share.hold(own)?;
            self.share.hold_solution(&named)?;
            self.groups.insert(key.clone(), (named, states));
        }
        let Some((_, states)) = self.groups.get_mut(&key) else {
            return Ok(());
        };
        for ((_, agg), state) in self.aggregates.iter().zip(states) {
            state.add(ctx, agg, solution, &self.share)?;
        }
        Ok(())
    }

    /// An aggregate without a value (`MIN` of nothing, a custom one) stays unbound.
    pub(super) fn solutions(self) -> impl Iterator<Item = Solution> + 'q
    where
        'b: 'q,
    {
        let aggregates = self.aggregates;
        self.groups
            .into_values()
            .map(move |(mut solution, states)| {
                for ((name, _), state) in aggregates.iter().zip(states) {
                    if let Some(value) = state.value() {
                        solution.insert(name.as_str().to_string(), value);
                    }
                }
                solution
            })
    }
}

/// One aggregate of one group.
struct Aggregate {
    /// The terms or solutions already counted, for a `DISTINCT` one.
    seen: Option<std::collections::HashSet<String>>,
    so_far: SoFar,
}

/// What the solutions of a group gave so far.
enum SoFar {
    Count(i64),
    Sum(Numeric),
    /// The sum and the number of the numeric terms.
    Avg(Numeric, i64),
    Extreme(Extreme, Option<Binding>),
    Concat(String, Option<String>),
    Sample(Option<Binding>),
    Unsupported,
}

impl Aggregate {
    fn of(agg: &AggregateExpression) -> Self {
        let (distinct, so_far) = match agg {
            AggregateExpression::CountSolutions { distinct } => (*distinct, SoFar::Count(0)),
            AggregateExpression::FunctionCall { name, distinct, .. } => (
                *distinct,
                match name {
                    AggregateFunction::Count => SoFar::Count(0),
                    AggregateFunction::Sum => SoFar::Sum(Numeric::Integer(0)),
                    AggregateFunction::Avg => SoFar::Avg(Numeric::Integer(0), 0),
                    AggregateFunction::Min => SoFar::Extreme(Extreme::Min, None),
                    AggregateFunction::Max => SoFar::Extreme(Extreme::Max, None),
                    AggregateFunction::GroupConcat { separator } => {
                        SoFar::Concat(separator.as_deref().unwrap_or(" ").to_string(), None)
                    }
                    AggregateFunction::Sample => SoFar::Sample(None),
                    AggregateFunction::Custom(_) => SoFar::Unsupported,
                },
            ),
        };
        Self {
            seen: distinct.then(std::collections::HashSet::new),
            so_far,
        }
    }

    /// Whether `form` is counted for the first time.
    fn is_new(&mut self, form: impl FnOnce() -> String, share: &Share<'_>) -> Result<bool, String> {
        let Some(seen) = &mut self.seen else {
            return Ok(true);
        };
        let form = form();
        if seen.contains(&form) {
            return Ok(false);
        }
        share.hold(text_bytes(&form) + 32)?;
        Ok(seen.insert(form))
    }

    fn add(
        &mut self,
        ctx: &Ctx,
        agg: &AggregateExpression,
        solution: &Solution,
        share: &Share<'_>,
    ) -> Result<(), String> {
        match agg {
            AggregateExpression::CountSolutions { .. } => {
                if self.is_new(|| canonical_solution(solution), share)? {
                    if let SoFar::Count(count) = &mut self.so_far {
                        *count += 1;
                    }
                }
                Ok(())
            }
            AggregateExpression::FunctionCall { expr, .. } => {
                // A solution in which the expression has no value does not count.
                let Some(term) = eval_term(ctx, expr, solution) else {
                    return Ok(());
                };
                match self.is_new(|| term.to_ntriples(), share)? {
                    true => self.so_far.add(term, share),
                    false => Ok(()),
                }
            }
        }
    }

    fn value(self) -> Option<Binding> {
        match self.so_far {
            SoFar::Count(count) => Some(Binding::integer(count)),
            SoFar::Sum(sum) => Some(sum.into_binding()),
            SoFar::Avg(_, 0) => Some(Numeric::Integer(0).into_binding()),
            SoFar::Avg(sum, count) => Some(
                sum.arith(ArithOp::Div, Numeric::Integer(count))
                    .unwrap_or(Numeric::Integer(0))
                    .into_binding(),
            ),
            SoFar::Extreme(_, best) => best,
            SoFar::Concat(_, text) => Some(Binding::string(text.unwrap_or_default())),
            SoFar::Sample(first) => first,
            SoFar::Unsupported => None,
        }
    }
}

impl SoFar {
    fn add(&mut self, term: Binding, share: &Share<'_>) -> Result<(), String> {
        // Numbers add up under type promotion; other terms are passed by.
        let plus = |sum: &Numeric, term: &Binding| {
            let number = term.numeric()?;
            Some(sum.arith(ArithOp::Add, number).unwrap_or(*sum))
        };
        match self {
            Self::Count(count) => *count += 1,
            Self::Sum(sum) => *sum = plus(sum, &term).unwrap_or(*sum),
            Self::Avg(sum, count) => {
                if let Some(more) = plus(sum, &term) {
                    (*sum, *count) = (more, *count + 1);
                }
            }
            // The ordering is the one `ORDER BY` uses.
            Self::Extreme(end, best) => {
                let order = cmp_binding(&Some(term.clone()), best);
                let better = match end {
                    Extreme::Min => order == std::cmp::Ordering::Less,
                    Extreme::Max => order == std::cmp::Ordering::Greater,
                };
                if best.is_none() || better {
                    *best = Some(term);
                }
            }
            Self::Concat(separator, text) => {
                if let Some(more) = term.str_value() {
                    share.hold(separator.len() + more.len())?;
                    match text {
                        Some(text) => {
                            text.push_str(separator);
                            text.push_str(&more);
                        }
                        None => *text = Some(more),
                    }
                }
            }
            Self::Sample(first) => {
                first.get_or_insert(term);
            }
            Self::Unsupported => {}
        }
        Ok(())
    }
}

/// Which end of the ordering a MIN/MAX aggregate takes.
#[derive(Clone, Copy)]
pub(super) enum Extreme {
    Min,
    Max,
}
