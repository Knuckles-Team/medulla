//! The evaluation of the algebra (MEDULLA-FEDERATED-QUERY-R768.4): each step hands its solutions
//! one by one to the next one. A step that has to hold something counts it into the budget of the
//! query.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use super::budget::{term_bytes, Share};
use super::*;

/// Why a step gets no further solution.
pub(super) enum Halt {
    /// The next step needs no more.
    Enough,
    /// The query ends with this refusal.
    Refused(String),
}

impl From<String> for Halt {
    fn from(refusal: String) -> Self {
        Self::Refused(refusal)
    }
}

pub(super) type Fed = Result<(), Halt>;
/// Takes the solutions of a step.
pub(super) type Sink<'s> = &'s mut dyn FnMut(Solution) -> Fed;

/// All solutions of `feed`, held as `step`.
pub(super) fn held<'b>(
    ctx: &Ctx<'b>,
    step: &'static str,
    feed: impl FnOnce(Sink<'_>) -> Fed,
) -> Result<(Vec<Solution>, Share<'b>), String> {
    let share = ctx.budget.share(step);
    let mut rows = Vec::new();
    match feed(&mut |solution| {
        share.hold_solution(&solution)?;
        rows.push(solution);
        Ok(())
    }) {
        Ok(()) | Err(Halt::Enough) => Ok((rows, share)),
        Err(Halt::Refused(refusal)) => Err(refusal),
    }
}

/// The solutions of `p` in a list, held as `step`.
pub(super) fn solutions_of<'b>(
    ctx: &Ctx<'b>,
    step: &'static str,
    p: &GraphPattern,
) -> Result<(Vec<Solution>, Share<'b>), String> {
    held(ctx, step, |sink| flow(ctx, p, sink))
}

/// Whether `p` has a solution.
pub(super) fn any_solution(ctx: &Ctx, p: &GraphPattern) -> Result<bool, String> {
    let mut found = false;
    match flow(ctx, p, &mut |_| {
        found = true;
        Err(Halt::Enough)
    }) {
        Ok(()) | Err(Halt::Enough) => Ok(found),
        Err(Halt::Refused(refusal)) => Err(refusal),
    }
}

fn feed_all(rows: impl IntoIterator<Item = Solution>, sink: Sink<'_>) -> Fed {
    rows.into_iter().try_for_each(sink)
}

/// Hand each solution of `p` to `sink`, for as long as the request of the query lasts.
pub(super) fn flow(ctx: &Ctx, p: &GraphPattern, sink: Sink<'_>) -> Fed {
    step(ctx, p, &mut |solution| {
        ctx.budget.go_on(1)?;
        sink(solution)
    })
}

fn step(ctx: &Ctx, p: &GraphPattern, sink: Sink<'_>) -> Fed {
    match p {
        GraphPattern::Bgp { patterns } => bgp(ctx, patterns, sink),
        GraphPattern::Path {
            subject,
            path,
            object,
        } => flow_path(ctx, (subject, path, object), sink),
        GraphPattern::Filter { expr, inner } => {
            let mut kept = |solution: Solution| match eval_filter(ctx, expr, &solution) {
                true => sink(solution),
                false => Ok(()),
            };
            match ServiceCall::of(inner) {
                Some(call) => feed_all(call.eval_filtered(ctx, expr)?, &mut kept),
                None => flow(ctx, inner, &mut kept),
            }
        }
        GraphPattern::Join { left, right } => join(ctx, left, right, sink),
        GraphPattern::LeftJoin {
            left,
            right,
            expression,
        } => left_join(ctx, (left, right), expression.as_ref(), sink),
        GraphPattern::Union { left, right } => {
            flow(ctx, left, sink)?;
            flow(ctx, right, sink)
        }
        // A nested `SELECT` binds its own variables only (CONCEPT:MEDULLA-KG.ontology.sub-select).
        GraphPattern::Project { inner, variables } => flow(ctx, inner, &mut |solution| {
            sink(projected(solution, variables))
        }),
        GraphPattern::Group {
            inner,
            variables,
            aggregates,
        } => {
            let mut groups = Groups::of(ctx, variables, aggregates);
            flow(ctx, inner, &mut |solution| Ok(groups.add(ctx, &solution)?))?;
            feed_all(groups.solutions(), sink)
        }
        // An expression in error leaves its variable unbound.
        GraphPattern::Extend {
            inner,
            variable,
            expression,
        } => flow(ctx, inner, &mut |mut solution| {
            if let Some(value) = eval_term(ctx, expression, &solution) {
                solution.insert(variable.as_str().to_string(), value);
            }
            sink(solution)
        }),
        GraphPattern::Graph { name, inner } => graph(ctx, name, inner, sink),
        GraphPattern::Distinct { inner } => {
            let share = ctx.budget.share("DISTINCT");
            let mut seen = std::collections::HashSet::new();
            flow(ctx, inner, &mut |solution| {
                let form = canonical_solution(&solution);
                if seen.contains(&form) {
                    return Ok(());
                }
                share.hold(form.len() + 48)?;
                seen.insert(form);
                sink(solution)
            })
        }
        GraphPattern::Reduced { inner } => flow(ctx, inner, sink),
        GraphPattern::Slice {
            inner,
            start,
            length,
        } => slice(ctx, inner, (*start, *length), sink),
        // A solution leaves when one of the other side agrees with it on a variable both bind
        // (CONCEPT:MEDULLA-KG.ontology.minus).
        GraphPattern::Minus { left, right } => {
            let (taken, _share) = solutions_of(ctx, "the right side of MINUS", right)?;
            flow(ctx, left, &mut |solution| {
                ctx.budget.go_on(taken.len())?;
                match taken.iter().any(|other| minus_compatible(&solution, other)) {
                    true => Ok(()),
                    false => sink(solution),
                }
            })
        }
        GraphPattern::OrderBy { inner, expression } => {
            let (mut rows, _share) = solutions_of(ctx, "ORDER BY", inner)?;
            sort_solutions(ctx, &mut rows, expression);
            feed_all(rows, sink)
        }
        GraphPattern::Values {
            variables,
            bindings,
        } => feed_all(values_solutions(variables, bindings), sink),
        GraphPattern::Service {
            name,
            inner,
            silent,
        } => {
            let call = ServiceCall {
                name,
                pattern: inner,
                silent: *silent,
            };
            feed_all(call.eval(ctx)?, sink)
        }
    }
}

pub(super) fn projected(solution: Solution, variables: &[Variable]) -> Solution {
    solution
        .into_iter()
        .filter(|(name, _)| variables.iter().any(|v| v.as_str() == name))
        .collect()
}

/// `GRAPH`: one named graph, or each of them with its name bound to the variable
/// (CONCEPT:MEDULLA-KG.query.named-graph-support).
fn graph(ctx: &Ctx, name: &NamedNodePattern, inner: &GraphPattern, sink: Sink<'_>) -> Fed {
    let variable = match name {
        NamedNodePattern::NamedNode(iri) => {
            return match ctx.ds.named_graph(iri.as_str()) {
                Some(view) => flow(&ctx.with_active(view), inner, sink),
                None => Ok(()),
            }
        }
        NamedNodePattern::Variable(variable) => variable.as_str(),
    };
    for (iri, view) in &ctx.ds.named {
        let named = Binding::iri(iri.as_str());
        flow(&ctx.with_active(*view), inner, &mut |mut solution| {
            if solution.get(variable).is_some_and(|held| *held != named) {
                return Ok(());
            }
            solution.insert(variable.to_string(), named.clone());
            sink(solution)
        })?;
    }
    Ok(())
}

/// `OFFSET` and `LIMIT`: the work ends with the last solution that is asked for.
fn slice(
    ctx: &Ctx,
    inner: &GraphPattern,
    (start, length): (usize, Option<usize>),
    sink: Sink<'_>,
) -> Fed {
    if length == Some(0) {
        return Ok(());
    }
    let end = length.map(|length| start.saturating_add(length));
    let (mut seen, mut complete) = (0, false);
    let mut wanted = |solution: Solution| {
        seen += 1;
        if seen > start {
            sink(solution)?;
        }
        if end == Some(seen) {
            complete = true;
            return Err(Halt::Enough);
        }
        Ok(())
    };
    let limit = length.filter(|_| start == 0);
    let narrowed = match limit {
        Some(limit) => service::eval_limited(ctx, inner, limit)?,
        None => None,
    };
    let fed = match narrowed {
        Some(rows) => feed_all(rows, &mut wanted),
        None => flow(ctx, inner, &mut wanted),
    };
    match fed {
        Err(Halt::Enough) if complete => Ok(()),
        fed => fed,
    }
}

/// One side of a join, held by what its solutions bind to `shared`, the variables that every
/// solution of both sides binds. Solutions that differ there cannot merge, so a solution of the
/// other side is compared with its candidates only.
pub(super) struct Table<'b> {
    shared: Vec<String>,
    rows: HashMap<Vec<Binding>, Vec<Solution>>,
    share: Share<'b>,
}

impl<'b> Table<'b> {
    fn new(ctx: &Ctx<'b>, shared: Vec<String>) -> Self {
        Self {
            shared,
            rows: HashMap::new(),
            share: ctx.budget.share("one side of a join"),
        }
    }

    /// The solutions of `feed`.
    fn fed(
        ctx: &Ctx<'b>,
        shared: Vec<String>,
        feed: impl FnOnce(Sink<'_>) -> Fed,
    ) -> Result<Self, Halt> {
        let mut table = Self::new(ctx, shared);
        feed(&mut |solution| Ok(table.add(solution)?))?;
        Ok(table)
    }

    fn key(&self, solution: &Solution) -> Vec<Binding> {
        let values = self.shared.iter().filter_map(|name| solution.get(name));
        values.cloned().collect()
    }

    fn add(&mut self, solution: Solution) -> Result<(), String> {
        let key = self.key(&solution);
        self.share.hold_solution(&solution)?;
        if let Some(rows) = self.rows.get_mut(&key) {
            rows.push(solution);
            return Ok(());
        }
        let entry = std::mem::size_of::<(Vec<Binding>, Vec<Solution>)>();
        let terms: usize = key.iter().map(term_bytes).sum();
        self.share
            .hold(2 * entry + key.len() * std::mem::size_of::<Binding>() + terms)?;
        self.rows.insert(key, vec![solution]);
        Ok(())
    }

    /// `solution` merged with each held one that agrees with it.
    fn merged<'t>(&'t self, solution: &'t Solution) -> impl Iterator<Item = Solution> + 't {
        let candidates = self.rows.get(&self.key(solution));
        candidates
            .into_iter()
            .flatten()
            .filter_map(move |other| merge(solution, other))
    }
}

/// The join of two lists, in the order of the left one.
pub(super) fn list_join(
    ctx: &Ctx,
    left: &[Solution],
    right: Vec<Solution>,
) -> Result<Vec<Solution>, String> {
    let shared = match (left.first(), right.first()) {
        (Some(_), Some(first)) => first
            .keys()
            .filter(|name| left.iter().chain(&right).all(|s| s.contains_key(*name)))
            .cloned()
            .collect(),
        _ => return Ok(Vec::new()),
    };
    let mut table = Table::new(ctx, shared);
    for solution in right {
        table.add(solution)?;
    }
    Ok(left.iter().flat_map(|one| table.merged(one)).collect())
}

fn join(ctx: &Ctx, left: &GraphPattern, right: &GraphPattern, sink: Sink<'_>) -> Fed {
    if let Some(call) = ServiceCall::of(right) {
        let (local, _share) = solutions_of(ctx, "the local side of SERVICE", left)?;
        return feed_all(call.eval_bind_join(ctx, &local)?, sink);
    }
    let shared = both(&certain(left), &certain(right));
    // The side that is not known to be the smaller one flows.
    let (kept, flows) = match (size(ctx, left), size(ctx, right)) {
        (Some(left_size), Some(right_size)) if left_size < right_size => (left, right),
        (Some(_), None) => (left, right),
        _ => (right, left),
    };
    let table = Table::fed(ctx, shared, |sink| flow(ctx, kept, sink))?;
    if table.rows.is_empty() {
        return Ok(());
    }
    flow(ctx, flows, &mut |solution| {
        table.merged(&solution).try_for_each(&mut *sink)
    })
}

/// `OPTIONAL`: a solution of the left side without a partner stays as it is.
fn left_join(
    ctx: &Ctx,
    (left, right): (&GraphPattern, &GraphPattern),
    filter: Option<&Expression>,
    sink: Sink<'_>,
) -> Fed {
    let shared = both(&certain(left), &certain(right));
    let table = Table::fed(ctx, shared, |sink| flow(ctx, right, sink))?;
    flow(ctx, left, &mut |solution| {
        let mut matched = false;
        for merged in table.merged(&solution) {
            ctx.budget.go_on(1)?;
            if filter.is_none_or(|filter| eval_filter(ctx, filter, &merged)) {
                matched = true;
                sink(merged)?;
            }
        }
        match matched {
            true => Ok(()),
            false => sink(solution),
        }
    })
}

/// A basic graph pattern: the triple pattern with the most statements flows, and each of the
/// others is held.
fn bgp(ctx: &Ctx, patterns: &[TriplePattern], sink: Sink<'_>) -> Fed {
    let sizes: Vec<u64> = patterns.iter().map(|tp| statement_count(ctx, tp)).collect();
    let Some(first) = (0..patterns.len()).max_by_key(|at| (sizes[*at], std::cmp::Reverse(*at)))
    else {
        return sink(Solution::new());
    };
    let mut bound = variables_of(&patterns[first]);
    let mut open: Vec<usize> = (0..patterns.len()).filter(|at| *at != first).collect();
    let mut order = Vec::new();
    while !open.is_empty() {
        // One that shares a variable comes before one that multiplies the solutions.
        let next = (0..open.len())
            .min_by_key(|at| {
                let own = variables_of(&patterns[open[*at]]);
                (own.is_disjoint(&bound) && !own.is_empty(), sizes[open[*at]])
            })
            .unwrap_or(0);
        let at = open.remove(next);
        let own = variables_of(&patterns[at]);
        order.push((at, both(&bound, &own)));
        bound.extend(own);
    }
    let mut tables = Vec::with_capacity(order.len());
    for (at, shared) in order {
        let pattern = &patterns[at];
        let table = Table::fed(ctx, shared, |sink| match_triple_pattern(ctx, pattern, sink))?;
        if table.rows.is_empty() {
            return Ok(());
        }
        tables.push(table);
    }
    match_triple_pattern(ctx, &patterns[first], &mut |solution| {
        joined(solution, &tables, sink)
    })
}

/// `solution` joined with each of `tables`.
fn joined(solution: Solution, tables: &[Table<'_>], sink: Sink<'_>) -> Fed {
    match tables {
        [] => sink(solution),
        [table, others @ ..] => table
            .merged(&solution)
            .try_for_each(|merged| joined(merged, others, &mut *sink)),
    }
}

fn both(left: &BTreeSet<String>, right: &BTreeSet<String>) -> Vec<String> {
    left.intersection(right).cloned().collect()
}

fn term_variable(term: &TermPattern) -> Option<String> {
    match term {
        TermPattern::Variable(v) => Some(v.as_str().to_string()),
        TermPattern::BlankNode(b) => Some(bnode_var(b)),
        _ => None,
    }
}

/// The variables a match of `tp` binds; a blank node of the query is one of them.
fn variables_of(tp: &TriplePattern) -> BTreeSet<String> {
    let predicate = match &tp.predicate {
        NamedNodePattern::Variable(v) => Some(v.as_str().to_string()),
        NamedNodePattern::NamedNode(_) => None,
    };
    [
        term_variable(&tp.subject),
        predicate,
        term_variable(&tp.object),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The variables that every solution of `p` binds.
fn certain(p: &GraphPattern) -> BTreeSet<String> {
    match p {
        GraphPattern::Bgp { patterns } => patterns.iter().flat_map(variables_of).collect(),
        GraphPattern::Path {
            subject, object, ..
        } => [subject, object]
            .into_iter()
            .filter_map(term_variable)
            .collect(),
        GraphPattern::Join { left, right } => &certain(left) | &certain(right),
        GraphPattern::Union { left, right } => &certain(left) & &certain(right),
        GraphPattern::LeftJoin { left, .. } | GraphPattern::Minus { left, .. } => certain(left),
        GraphPattern::Project { inner, variables }
        | GraphPattern::Group {
            inner, variables, ..
        } => {
            let mut inner = certain(inner);
            inner.retain(|name| variables.iter().any(|v| v.as_str() == name));
            inner
        }
        GraphPattern::Graph { name, inner } => {
            let mut inner = certain(inner);
            if let NamedNodePattern::Variable(v) = name {
                inner.insert(v.as_str().to_string());
            }
            inner
        }
        GraphPattern::Filter { inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::Slice { inner, .. }
        | GraphPattern::OrderBy { inner, .. } => certain(inner),
        GraphPattern::Values {
            variables,
            bindings,
        } => variables
            .iter()
            .enumerate()
            .filter(|(at, _)| {
                bindings
                    .iter()
                    .all(|row| row.get(*at).is_some_and(Option::is_some))
            })
            .map(|(_, v)| v.as_str().to_string())
            .collect(),
        // An endpoint may leave any variable open.
        GraphPattern::Service { .. } => BTreeSet::new(),
    }
}

/// About how many solutions `p` has; `None` when nothing is known.
fn size(ctx: &Ctx, p: &GraphPattern) -> Option<u64> {
    match p {
        GraphPattern::Bgp { patterns } => {
            Some(patterns.iter().map(|tp| statement_count(ctx, tp)).max()?)
        }
        GraphPattern::Join { left, right } => Some(size(ctx, left)?.max(size(ctx, right)?)),
        GraphPattern::Union { left, right } => {
            Some(size(ctx, left)?.saturating_add(size(ctx, right)?))
        }
        GraphPattern::LeftJoin { left, .. } | GraphPattern::Minus { left, .. } => size(ctx, left),
        GraphPattern::Filter { inner, .. }
        | GraphPattern::Extend { inner, .. }
        | GraphPattern::Distinct { inner }
        | GraphPattern::Reduced { inner }
        | GraphPattern::OrderBy { inner, .. }
        | GraphPattern::Project { inner, .. }
        | GraphPattern::Group { inner, .. } => size(ctx, inner),
        GraphPattern::Slice { inner, length, .. } => match (size(ctx, inner), length) {
            (Some(size), Some(length)) => Some(size.min(*length as u64)),
            (size, length) => size.or(length.map(|length| length as u64)),
        },
        GraphPattern::Graph {
            name: NamedNodePattern::NamedNode(iri),
            inner,
        } => match ctx.ds.named_graph(iri.as_str()) {
            Some(view) => size(&ctx.with_active(view), inner),
            None => Some(0),
        },
        GraphPattern::Values { bindings, .. } => Some(bindings.len() as u64),
        GraphPattern::Path { .. } | GraphPattern::Graph { .. } | GraphPattern::Service { .. } => {
            None
        }
    }
}

/// A pattern, and its solutions.
type Answered = (GraphPattern, Rc<Vec<Solution>>);

/// What the `EXISTS` patterns of a query answered for each graph; each is evaluated once. An
/// answer is found by the place of its pattern, and counts for an equal pattern only: a pattern
/// that a step makes for itself can lie where another one was.
#[derive(Default)]
pub(super) struct Existing {
    kept: RefCell<HashMap<(usize, usize), Answered>>,
    /// Whether each pattern is evaluated each time over lists, as the reference of the tests.
    #[cfg(test)]
    by_lists: bool,
    /// The definitions of the assets of each graph.
    pub(super) definitions: RefCell<HashMap<usize, Rc<scalar::Definitions>>>,
}

#[cfg(test)]
impl Existing {
    /// Keeps nothing: the reference of the tests.
    pub(super) fn by_lists() -> Self {
        Self {
            by_lists: true,
            ..Self::default()
        }
    }
}

/// What tells the active graph from the others of its dataset.
pub(super) fn graph_key(ctx: &Ctx) -> usize {
    std::ptr::from_ref(ctx.active).cast::<()>() as usize
}

/// The solutions of the pattern of an `EXISTS`; `None` when it cannot be evaluated.
pub(super) fn existing(ctx: &Ctx, p: &GraphPattern) -> Option<Rc<Vec<Solution>>> {
    // The query ends with this refusal, so nothing is evaluated for it any more.
    if ctx.refusal.get().is_some() {
        return None;
    }
    #[cfg(test)]
    if ctx.existing.by_lists {
        let solutions = super::flow_tests::lists::eval_pattern(ctx, p);
        return solutions.ok().map(Rc::new);
    }
    let key = (std::ptr::from_ref(p) as usize, graph_key(ctx));
    if let Some((of, kept)) = ctx.existing.kept.borrow().get(&key) {
        if of == p {
            return Some(Rc::clone(kept));
        }
    }
    match solutions_of(ctx, "EXISTS", p) {
        Ok((solutions, share)) => {
            share.until_the_end();
            let solutions = Rc::new(solutions);
            let mut kept = ctx.existing.kept.borrow_mut();
            kept.insert(key, (p.clone(), Rc::clone(&solutions)));
            Some(solutions)
        }
        Err(refusal) => {
            // An expression in error is no answer to a query above its budget. A graph that can
            // not be read has refused already.
            if refusal.starts_with(READ_TOO_LARGE) {
                ctx.refuse(refusal);
            }
            None
        }
    }
}
