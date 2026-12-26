use super::*;

// ── BGP — match each triple pattern, join on shared variables ───────────────────

pub(super) fn eval_bgp(ctx: &Ctx, patterns: &[TriplePattern]) -> Vec<Solution> {
    let mut acc: Vec<Solution> = vec![Solution::new()];
    for tp in patterns {
        acc = hash_join(&acc, &match_triple_pattern(ctx, tp));
        if acc.is_empty() {
            break;
        }
    }
    acc
}

/// Property-path evaluation (CONCEPT:MEDULLA-KG.query.sparql-completeness). spargebra DESUGARS a sequence path
/// (`p1/p2`) into a BGP with anonymous-bnode intermediates, so a single-predicate
/// path reaching here is handled by the one-triple-pattern matcher. The variable-
/// length / combinator forms (`p+`, `p*`, `p?`, alternative `a|b`, inverse `^p`, and
/// their nesting) are evaluated by [`path_pairs`]: it computes the `(start, end)`
/// resource pairs the path connects, then binds subject/object against them.
pub(super) fn eval_path(
    ctx: &Ctx,
    subject: &TermPattern,
    path: &PropertyPathExpression,
    object: &TermPattern,
) -> Result<Vec<Solution>, String> {
    // A single named predicate stays the literal/edge triple-pattern matcher (it also
    // matches literal-valued predicates, which the resource-only path engine doesn't).
    if let PropertyPathExpression::NamedNode(n) = path {
        let pred = oxrdf::NamedNode::new(n.as_str()).map_err(|e| e.to_string())?;
        let tp = TriplePattern {
            subject: subject.clone(),
            predicate: NamedNodePattern::NamedNode(pred),
            object: object.clone(),
        };
        return Ok(match_triple_pattern(ctx, &tp));
    }

    // The combinator forms resolve over RESOURCE edges (a property path connects nodes,
    // not literals). Enumerate the connected pairs, then bind the subject/object terms.
    let pairs = path_pairs(ctx, path)?;
    let mut out = Vec::new();
    for (s, o) in pairs {
        let mut sol = Solution::new();
        if !bind_subject(subject, &s, &mut sol) {
            continue;
        }
        if !bind_object_node(object, &o, &mut sol) {
            continue;
        }
        out.push(sol);
    }
    Ok(out)
}

/// All `(start, end)` resource-node id pairs the property `path` connects, over the
/// GraphView's typed edges. Recurses on the path combinators:
///   * `NamedNode(p)`  → every edge typed `p`.
///   * `Reverse(p)`    → the pairs of `p` flipped (`^p`).
///   * `Sequence(a,b)` → join: `a` then `b` (shared midpoint).
///   * `Alternative(a,b)` → the union of both.
///   * `OneOrMore(p)`  → transitive closure (`p+`, ≥1 hop).
///   * `ZeroOrMore(p)` → reflexive-transitive closure (`p*`, incl. identity on EVERY
///     node, per SPARQL `x p* x`).
///   * `ZeroOrOne(p)`  → `p` ∪ identity (`p?`).
pub(super) fn path_pairs(
    ctx: &Ctx,
    path: &PropertyPathExpression,
) -> Result<Vec<(String, String)>, String> {
    Ok(match path {
        PropertyPathExpression::NamedNode(n) => edge_pairs(ctx, n.as_str()),
        PropertyPathExpression::Reverse(inner) => path_pairs(ctx, inner)?
            .into_iter()
            .map(|(s, o)| (o, s))
            .collect(),
        PropertyPathExpression::Sequence(a, b) => path_pairs_sequence(ctx, a, b)?,
        PropertyPathExpression::Alternative(a, b) => {
            let mut out = path_pairs(ctx, a)?;
            out.extend(path_pairs(ctx, b)?);
            dedup_pairs(out)
        }
        PropertyPathExpression::OneOrMore(inner) => {
            let base = path_pairs(ctx, inner)?;
            transitive_closure(&base, false, ctx)
        }
        PropertyPathExpression::ZeroOrMore(inner) => {
            let base = path_pairs(ctx, inner)?;
            transitive_closure(&base, true, ctx)
        }
        PropertyPathExpression::ZeroOrOne(inner) => path_pairs_zero_or_one(ctx, inner)?,
        // Negated property set `!(p1|…|pn)` (CONCEPT:MEDULLA-KG.ontology.negated-property-set): every resource edge whose
        // projected predicate IRI is NOT one of the negated predicates.
        PropertyPathExpression::NegatedPropertySet(preds) => {
            let negated: std::collections::HashSet<String> =
                preds.iter().map(|p| p.as_str().to_string()).collect();
            negated_edge_pairs(ctx, &negated)
        }
    })
}

/// The `Sequence(a, b)` arm of [`path_pairs`]: `a`'s object joined to `b`'s subject.
pub(super) fn path_pairs_sequence(
    ctx: &Ctx,
    a: &PropertyPathExpression,
    b: &PropertyPathExpression,
) -> Result<Vec<(String, String)>, String> {
    let left = path_pairs(ctx, a)?;
    let right = path_pairs(ctx, b)?;
    let onward = path_pairs_adjacency(&right);
    let mut out = Vec::new();
    for (s, mid) in &left {
        for o in onward.get(mid.as_str()).into_iter().flatten() {
            out.push((s.clone(), (*o).to_string()));
        }
    }
    Ok(dedup_pairs(out))
}

/// The `ZeroOrOne(inner)` arm of [`path_pairs`]: `inner`'s pairs plus the identity
/// pair on every node (`x p? x`).
pub(super) fn path_pairs_zero_or_one(
    ctx: &Ctx,
    inner: &PropertyPathExpression,
) -> Result<Vec<(String, String)>, String> {
    let mut out = path_pairs(ctx, inner)?;
    let ends: Vec<String> = out.iter().flat_map(|(s, o)| [s, o]).cloned().collect();
    out.extend(ends.into_iter().map(|id| (id.clone(), id)));
    for id in ctx.active.node_properties.keys() {
        let iri = ctx.proj.node_iri(id);
        out.push((iri.clone(), iri));
    }
    Ok(dedup_pairs(out))
}

/// Every `(subject, object)` resource pair carrying a typed edge whose projected
/// predicate IRI is NOT in `negated` — the negated property set `!p` (CONCEPT:MEDULLA-KG.ontology.negated-property-set).
pub(super) fn negated_edge_pairs(
    ctx: &Ctx,
    negated: &std::collections::HashSet<String>,
) -> Vec<(String, String)> {
    dedup_pairs(pairs_where(ctx, |predicate| !negated.contains(predicate)))
}

/// Every `(subject, object)` resource pair carrying a typed edge whose projected
/// predicate IRI equals `pred` (the path predicate, already a full IRI from spargebra).
/// Subject/object are projected node IRIs so pairs match query terms + bind consistently.
pub(super) fn edge_pairs(ctx: &Ctx, pred: &str) -> Vec<(String, String)> {
    let one = TripleIndex::of(ctx.active)
        .edges()
        .filter(|(relation, _)| ctx.proj.pred_iri(relation) == pred)
        .count()
        <= 1;
    let mut pairs = pairs_where(ctx, |predicate| predicate == pred);
    pairs.extend(core_tree::statements(ctx, pred).cloned());
    // Two stored relations may project to one predicate; a pair counts once.
    if one {
        pairs
    } else {
        dedup_pairs(pairs)
    }
}

/// The projected pair of every edge whose projected predicate `takes`, once for each relation.
fn pairs_where(ctx: &Ctx, takes: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    let index = TripleIndex::of(ctx.active);
    let mut out = Vec::new();
    for (relation, edges) in index.edges() {
        if !takes(&ctx.proj.pred_iri(relation)) {
            continue;
        }
        out.extend(edges.iter().map(|edge| {
            (
                ctx.proj.node_iri(index.id(edge.subject)),
                ctx.proj.node_iri(index.id(edge.object)),
            )
        }));
    }
    out
}

/// Transitive closure of `base` edge pairs. `reflexive` adds the identity pair on
/// EVERY graph node (the `p*` semantics: `x p* x` for any `x`, even isolated nodes).
pub(super) fn transitive_closure(
    base: &[(String, String)],
    reflexive: bool,
    ctx: &Ctx,
) -> Vec<(String, String)> {
    use std::collections::HashSet;
    let adj = path_pairs_adjacency(base);
    let starts: HashSet<&str> = base.iter().map(|(s, _)| s.as_str()).collect();
    let mut out = bfs_reachable_pairs(&adj, &starts);
    if reflexive {
        // The ends of the base are nodes of the graph, also those that only the core names.
        for id in base.iter().flat_map(|(s, o)| [s, o]) {
            out.insert((id.clone(), id.clone()));
        }
        for id in ctx.active.node_properties.keys() {
            let iri = ctx.proj.node_iri(id);
            out.insert((iri.clone(), iri));
        }
    }
    out.into_iter().collect()
}

/// Adjacency list (`subject → objects`) over the `base` edge pairs, for the BFS in
/// [`bfs_reachable_pairs`].
pub(super) fn path_pairs_adjacency(
    base: &[(String, String)],
) -> std::collections::HashMap<&str, Vec<&str>> {
    let mut adj: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
    for (s, o) in base {
        adj.entry(s.as_str()).or_default().push(o.as_str());
    }
    adj
}

/// BFS reachability (≥1 hop) from each of `starts` over `adj`, as `(start, reached)`
/// pairs.
pub(super) fn bfs_reachable_pairs<'a>(
    adj: &std::collections::HashMap<&'a str, Vec<&'a str>>,
    starts: &std::collections::HashSet<&'a str>,
) -> std::collections::HashSet<(String, String)> {
    let mut out = std::collections::HashSet::new();
    for &start in starts {
        let mut stack = vec![start];
        let mut visited: std::collections::HashSet<&str> = std::collections::HashSet::new();
        while let Some(cur) = stack.pop() {
            let Some(next) = adj.get(cur) else { continue };
            for &n in next {
                if visited.insert(n) {
                    out.insert((start.to_string(), n.to_string()));
                    stack.push(n);
                }
            }
        }
    }
    out
}

pub(super) fn dedup_pairs(v: Vec<(String, String)>) -> Vec<(String, String)> {
    use std::collections::HashSet;
    let mut seen = HashSet::new();
    v.into_iter().filter(|p| seen.insert(p.clone())).collect()
}

/// Resolve ONE triple pattern against the GraphView under the LPG→RDF projection
/// `proj`. Predicate may be an IRI or a variable; object an IRI/literal/variable;
/// subject an IRI/bnode/variable. Subject/object resource IRIs, property/edge predicate
/// IRIs, and the synthesized `rdf:type` object are all produced by `proj` so the
/// projected triples match the caller's vocabulary (CONCEPT:MEDULLA-KG.ontology.lpg-rdf-projection-vocabulary).
pub(super) fn match_triple_pattern(ctx: &Ctx, tp: &TriplePattern) -> Vec<Solution> {
    let index = TripleIndex::of(ctx.active);
    let mut out = Vec::new();
    match_edges(ctx, &index, tp, &mut out);
    match_types(ctx, &index, tp, &mut out);
    match_links(ctx, &index, tp, &mut out);
    match_literals(ctx, &index, tp, &mut out);
    out
}

/// Bind one candidate triple whose object is a resource.
fn bind_resources(
    tp: &TriplePattern,
    (subject, predicate, object): (&str, &str, &str),
) -> Option<Solution> {
    // A named term that differs is found before anything is bound.
    if !may_be(&tp.subject, subject) || !may_be(&tp.object, object) {
        return None;
    }
    let mut sol = Solution::new();
    (bind_subject(&tp.subject, subject, &mut sol)
        && bind_predicate_iri(&tp.predicate, predicate, &mut sol)
        && bind_object_node(&tp.object, object, &mut sol))
    .then_some(sol)
}

/// Whether `pattern` may bind the resource `node_id`.
fn may_be(pattern: &TermPattern, node_id: &str) -> bool {
    match pattern {
        TermPattern::NamedNode(n) => names_node(n, node_id),
        _ => true,
    }
}

/// Whether the predicate of `tp` may bind `predicate`.
fn may_state(tp: &TriplePattern, predicate: &str) -> bool {
    match &tp.predicate {
        NamedNodePattern::NamedNode(n) => n.as_str() == predicate,
        NamedNodePattern::Variable(_) => true,
    }
}

/// EDGE patterns: the object is a resource.
fn match_edges(ctx: &Ctx, index: &TripleIndex, tp: &TriplePattern, out: &mut Vec<Solution>) {
    for (relation, edges) in index.edges() {
        let predicate = ctx.proj.pred_iri(relation);
        if !may_state(tp, &predicate) {
            continue;
        }
        for edge in edges {
            let subject = ctx.proj.node_iri(index.id(edge.subject));
            let object = ctx.proj.node_iri(index.id(edge.object));
            if let Some(sol) = bind_resources(tp, (&subject, &predicate, &object)) {
                out.extend(std::iter::repeat_n(sol, edge.copies as usize));
            }
        }
    }
    if let NamedNodePattern::NamedNode(predicate) = &tp.predicate {
        let predicate = predicate.as_str();
        for (subject, object) in core_tree::statements(ctx, predicate) {
            out.extend(bind_resources(tp, (subject, predicate, object)));
        }
    }
}

/// `rdf:type` synthesis from the node `type`/`node_type` field. In the IDENTITY
/// projection this is `None` (no synthesis — `rdf:type` comes from explicit typing
/// edges, the prior behavior). Under a namespaced projection it yields `<subj>
/// rdf:type <base + CamelCase(type)>`, matching AU's materialization.
fn match_types(ctx: &Ctx, index: &TripleIndex, tp: &TriplePattern, out: &mut Vec<Solution>) {
    if !may_state(tp, RDF_TYPE_IRI) {
        return;
    }
    for (class, nodes) in index.types() {
        for node in nodes {
            let key = index.id(*node);
            let Some(object) = ctx.proj.node_type_iri(key, class) else {
                continue;
            };
            out.extend(bind_resources(
                tp,
                (&ctx.proj.node_iri(key), RDF_TYPE_IRI, &object),
            ));
        }
    }
}

/// Links a reasoning pass entailed over an already-connected pair.
fn match_links(ctx: &Ctx, index: &TripleIndex, tp: &TriplePattern, out: &mut Vec<Solution>) {
    for (predicate, links) in index.links() {
        let predicate = ctx.proj.pred_iri(predicate);
        if !may_state(tp, &predicate) {
            continue;
        }
        for (node, object) in links {
            let subject = ctx.proj.node_iri(index.id(*node));
            let object = ctx.proj.node_iri(object);
            out.extend(bind_resources(tp, (&subject, &predicate, &object)));
        }
    }
}

/// LITERAL patterns: each scalar / typed-cell property (other than `type`/`node_type`,
/// emitted as `rdf:type` above / engine bookkeeping) → a literal triple. Only the rows of the
/// nodes that hold a wanted key are decoded.
fn match_literals(ctx: &Ctx, index: &TripleIndex, tp: &TriplePattern, out: &mut Vec<Solution>) {
    if matches!(tp.object, TermPattern::NamedNode(_)) {
        return; // a resource pattern can't match a literal
    }
    let mut nodes: Vec<u32> = index
        .literals()
        .filter(|(key, _)| may_state(tp, &ctx.proj.pred_iri(key)))
        .flat_map(|(_, nodes)| nodes.iter().copied())
        .collect();
    nodes.sort_unstable();
    nodes.dedup();
    for node in nodes {
        let id = index.id(node);
        let subject = ctx.proj.node_iri(id);
        if !may_be(&tp.subject, &subject) {
            continue;
        }
        let Some(blob) = ctx.active.node_properties.get(id) else {
            continue;
        };
        if let Ok(serde_json::Value::Object(obj)) =
            medulla_types::msgpack::decode_property_value(blob)
        {
            match_literals_of(ctx, tp, &obj, &subject, out);
        }
    }
}

fn match_literals_of(
    ctx: &Ctx,
    tp: &TriplePattern,
    obj: &serde_json::Map<String, serde_json::Value>,
    subject: &str,
    out: &mut Vec<Solution>,
) {
    for (key, cell) in literal_cells(obj) {
        let predicate = ctx.proj.pred_iri(key);
        if !may_state(tp, &predicate) {
            continue;
        }
        let Some(literal) = Binding::from_cell(cell) else {
            continue;
        };
        let mut sol = Solution::new();
        if bind_subject(&tp.subject, subject, &mut sol)
            && bind_predicate_iri(&tp.predicate, &predicate, &mut sol)
            && bind_object_literal(&tp.object, &literal, &mut sol)
        {
            out.push(sol);
        }
    }
}

/// Every `(property key, literal cell)` a node blob asserts (EH-583): each ordinary
/// property plus EVERY value parked in the reserved multivalue cell, which is where a
/// subject's second-and-later values of one predicate live. A list-valued property (a
/// JSON array at an ordinary key, as a record ingest stores `machineKey`) contributes
/// one cell per element under the same key; element order is not significant, and an
/// element that is itself a list yields no cell. `type`/`node_type` (the `rdf:type`
/// synthesis / engine bookkeeping) are not literal triples, and neither are the
/// write-time identity stamps (the tenant placement key and the RLS owner keys,
/// MEDULLA-IDENTITY-R727.1): engine bookkeeping that materialises as literal triples
/// is never query-visible. Reading only the ordinary
/// keys would bind just the first value of a multi-valued property.
pub(super) fn literal_cells(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> impl Iterator<Item = (&str, &serde_json::Value)> {
    let extras = obj
        .get(RDF_MULTI_VALUE_KEY)
        .and_then(serde_json::Value::as_object)
        .into_iter()
        .flatten()
        .flat_map(|(k, cells)| {
            let values = cells.as_array().into_iter().flatten();
            values.map(move |cell| (k.as_str(), cell))
        });
    obj.iter()
        .filter(|(k, _)| {
            let key = k.as_str();
            let reserved = key == medulla_graph_core::inference_keys::INFERRED_LINKS_KEY;
            let stamp = crate::mapping::is_identity_stamp_key(key);
            !reserved && !stamp && !matches!(key, "type" | "node_type" | RDF_MULTI_VALUE_KEY)
        })
        .flat_map(|(k, cell)| {
            let elements = match cell {
                serde_json::Value::Array(items) => items.as_slice(),
                single => std::slice::from_ref(single),
            };
            elements.iter().map(move |element| (k.as_str(), element))
        })
        .chain(extras)
}

/// The variable name a query blank node binds under. A blank node in a QUERY
/// pattern is a non-distinguished variable (SPARQL semantics) — spargebra desugars
/// a sequence property path `p1/p2` into a BGP whose intermediate is exactly such a
/// bnode. We key it in the solution by a reserved name so it joins like any other
/// variable but is dropped from the projected output (it isn't in `collect_vars`).
pub(super) fn bnode_var(b: &spargebra::term::BlankNode) -> String {
    format!("__bnode__{}", b.as_str())
}

/// Whether the IRI `n` names the node `node_id`: the term the key binds to a variable,
/// so an IRI a query answered matches again when it is written into the next query.
fn names_node(n: &spargebra::term::NamedNode, node_id: &str) -> bool {
    matches!(Binding::from_node_key(node_id), Binding::Iri(iri) if iri == n.as_str())
}

pub(super) fn bind_subject(pat: &TermPattern, node_id: &str, sol: &mut Solution) -> bool {
    match pat {
        TermPattern::Variable(v) => {
            sol.insert(v.as_str().to_string(), Binding::from_node_key(node_id));
            true
        }
        TermPattern::NamedNode(n) => names_node(n, node_id),
        TermPattern::BlankNode(b) => {
            sol.insert(bnode_var(b), Binding::from_node_key(node_id));
            true
        }
        _ => false,
    }
}

pub(super) fn bind_predicate_iri(
    pat: &NamedNodePattern,
    pred_iri: &str,
    sol: &mut Solution,
) -> bool {
    match pat {
        NamedNodePattern::Variable(v) => {
            sol.insert(v.as_str().to_string(), Binding::iri(pred_iri));
            true
        }
        NamedNodePattern::NamedNode(n) => n.as_str() == pred_iri,
    }
}

pub(super) fn bind_object_node(pat: &TermPattern, node_id: &str, sol: &mut Solution) -> bool {
    match pat {
        TermPattern::Variable(v) => {
            sol.insert(v.as_str().to_string(), Binding::from_node_key(node_id));
            true
        }
        TermPattern::NamedNode(n) => names_node(n, node_id),
        TermPattern::BlankNode(b) => {
            sol.insert(bnode_var(b), Binding::from_node_key(node_id));
            true
        }
        TermPattern::Literal(_) => false, // a literal pattern can't match a resource
        // RDF-star (CONCEPT:MEDULLA-KG.ontology.concept-5): a quoted-triple object pattern does not match a
        // plain resource node (LPG persistence of quoted triples is a documented
        // follow-up; quoted triples round-trip natively via parse/serialize).
        TermPattern::Triple(_) => false,
    }
}

pub(super) fn bind_object_literal(pat: &TermPattern, lit: &Binding, sol: &mut Solution) -> bool {
    match pat {
        TermPattern::Variable(v) => {
            sol.insert(v.as_str().to_string(), lit.clone());
            true
        }
        TermPattern::Literal(l) => Binding::from_query_literal(l) == *lit,
        _ => false, // a resource pattern can't match a literal
    }
}

/// Merge two solutions if they agree on every shared variable.
pub(super) fn merge(a: &Solution, b: &Solution) -> Option<Solution> {
    if b.iter()
        .any(|(k, v)| a.get(k).is_some_and(|held| held != v))
    {
        return None;
    }
    let mut out = a.clone();
    for (k, v) in b {
        if !out.contains_key(k) {
            out.insert(k.clone(), v.clone());
        }
    }
    Some(out)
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

pub(super) fn hash_join(l: &[Solution], r: &[Solution]) -> Vec<Solution> {
    let candidates = Candidates::of(l, r);
    l.iter().flat_map(|a| candidates.merged(a)).collect()
}

pub(super) fn left_join(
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

// ── FILTER — a small expression evaluator (the increment's subset) ──────────────

#[cfg(test)]
mod join_tests {
    use super::*;

    /// Solutions over four variables, each bound or not, with few values, so that every kind of
    /// overlap occurs.
    fn solutions(seed: &mut u64, always: &[&str], count: usize) -> Vec<Solution> {
        let mut next = |below: u64| {
            *seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (*seed >> 33) % below
        };
        (0..count)
            .map(|_| {
                let mut solution = Solution::new();
                for name in ["a", "b", "c", "d"] {
                    if always.contains(&name) || next(3) == 0 {
                        solution.insert(name.to_string(), Binding::integer(next(4) as i64));
                    }
                }
                solution
            })
            .collect()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R055
    #[test]
    fn a_join_by_shared_values_gives_the_pairs_of_the_nested_loop_in_their_order() {
        let mut seed = 7;
        let sides: [(&[&str], &[&str]); 5] = [
            (&["a"], &["a"]),
            (&["a", "b"], &["b", "a"]),
            (&["a"], &["b"]),
            (&[], &["a"]),
            (&[], &[]),
        ];
        for round in 0..200 {
            let (left, right) = sides[round % sides.len()];
            let l = solutions(&mut seed, left, round % 9);
            let r = solutions(&mut seed, right, (round / 3) % 11);
            let nested: Vec<Solution> = l
                .iter()
                .flat_map(|a| r.iter().filter_map(move |b| merge(a, b)))
                .collect();
            assert_eq!(hash_join(&l, &r), nested, "round {round}");
        }
    }
}
