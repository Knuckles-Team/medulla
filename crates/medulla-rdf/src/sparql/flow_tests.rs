//! The flowing evaluation against the one over lists, and its budget.

use medulla_graph_core::graph::GraphCore;

use super::flow::{held, list_join};
use super::*;

pub(super) mod lists;

/// The matches of `tp` in a list.
pub(in crate::sparql) fn matches(ctx: &Ctx, tp: &TriplePattern) -> Vec<Solution> {
    let rows = held(ctx, "a test", |sink| match_triple_pattern(ctx, tp, sink));
    rows.map(|(rows, _share)| rows).unwrap()
}

/// The matches of a property path in a list.
fn eval_path(
    ctx: &Ctx,
    subject: &TermPattern,
    path: &PropertyPathExpression,
    object: &TermPattern,
) -> Result<Vec<Solution>, String> {
    let rows = held(ctx, "a test", |sink| {
        flow_path(ctx, (subject, path, object), sink)
    });
    rows.map(|(rows, _share)| rows)
}

/// Run `work` in the context of a query over `ds`.
fn with_ctx<T>(ds: &Dataset, work: impl FnOnce(&Ctx) -> T) -> T {
    in_ctx(ds, Existing::default(), work)
}

fn in_ctx<T>(ds: &Dataset, existing: Existing, work: impl FnOnce(&Ctx) -> T) -> T {
    let (proj, env) = (Projection::raw(), QueryEnv::unbased());
    let refusal = std::sync::OnceLock::new();
    let budget = ReadBudget::of(ds.read_max_bytes);
    work(&Ctx {
        ds,
        active: ds.default,
        core_tree: ds.core_tree,
        proj: &proj,
        service: None,
        env: &env,
        refusal: &refusal,
        budget: &budget,
        existing: &existing,
    })
}

/// A graph that is never in memory whole: a node or a pair of nodes is in one of its parts.
struct Split(Vec<GraphView>);

impl Split {
    fn of(view: &GraphView, parts: usize) -> Self {
        let mut split: Vec<GraphView> = (0..parts).map(|_| GraphView::default()).collect();
        for (at, (id, row)) in view.node_properties.iter().enumerate() {
            let part = &mut split[at % parts];
            part.node_properties.insert(id.clone(), row.clone());
        }
        for (at, (pair, rows)) in view.edge_properties.iter().enumerate() {
            let part = &mut split[at % parts];
            part.edge_properties.insert(pair.clone(), rows.clone());
        }
        Self(split)
    }
}

impl RowSource for Split {
    fn each(&self, nodes: Option<&[String]>, take: PartSink<'_>) -> Result<(), String> {
        for part in &self.0 {
            let mut wanted = GraphView::default();
            let named = |id: &String| nodes.is_none_or(|nodes| nodes.contains(id));
            for (id, row) in part.node_properties.iter().filter(|(id, _)| named(id)) {
                wanted.node_properties.insert(id.clone(), row.clone());
            }
            let pairs = part.edge_properties.iter();
            for (pair, rows) in pairs.filter(|((subject, _), _)| named(subject)) {
                wanted.edge_properties.insert(pair.clone(), rows.clone());
            }
            if take(&wanted).is_break() {
                break;
            }
        }
        Ok(())
    }

    fn rows(&self) -> u64 {
        self.0.iter().map(RowSource::rows).sum()
    }
}

/// Numbers that follow from their seed.
struct Draw(u64);

impl Draw {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % limit
    }

    fn one<'t>(&mut self, of: &[&'t str]) -> &'t str {
        of[self.below(of.len())]
    }

    /// A small graph of resources, numbers and texts, with equal statements in two spellings.
    fn view(&mut self) -> GraphView {
        let core = GraphCore::new();
        let mut text = String::new();
        for _ in 0..48 {
            let object = match self.below(3) {
                0 => format!("{}", self.below(4)),
                1 => format!("\"{}\"", self.one(&["x", "y", ""])),
                _ => format!("<http://x/n{}>", self.below(6)),
            };
            let (subject, predicate) = (self.below(6), self.below(3));
            text.push_str(&format!(
                "<http://x/n{subject}> <http://x/p{predicate}> {object} .\n"
            ));
        }
        let triples = crate::mapping::parse_turtle(&text).unwrap();
        crate::mapping::load_triples(
            &core,
            &mut crate::mapping::IriStore::default(),
            "__commons__",
            triples,
        )
        .unwrap();
        core.analysis_snapshot()
    }

    fn triples(&mut self) -> String {
        const ENDS: [&str; 6] = ["?a", "?b", "?c", "?a", "?b", "<http://x/n1>"];
        const PREDICATES: [&str; 6] = [
            "<http://x/p0>",
            "<http://x/p1>",
            "<http://x/p2>",
            "?p",
            "<http://x/p0>/<http://x/p1>",
            "(<http://x/p0>|^<http://x/p1>)+",
        ];
        let mut out = String::new();
        for _ in 0..1 + self.below(3) {
            let object = match self.below(6) {
                0 => "2",
                _ => self.one(&ENDS),
            };
            let (subject, predicate) = (self.one(&ENDS), self.one(&PREDICATES));
            out.push_str(&format!("{subject} {predicate} {object} . "));
        }
        out
    }

    fn group(&mut self, depth: usize) -> String {
        let mut out = self.triples();
        if depth == 0 {
            return out;
        }
        for _ in 0..1 + self.below(2) {
            let inner = self.group(depth - 1);
            out.push_str(&match self.below(13) {
                0 => format!("OPTIONAL {{ {inner} }} "),
                1 => format!("OPTIONAL {{ {inner} FILTER(?a != ?b) }} "),
                2 => format!("{{ {inner} }} UNION {{ {} }} ", self.triples()),
                3 => format!("MINUS {{ {inner} }} "),
                4 => format!("FILTER EXISTS {{ {inner} }} "),
                5 => format!("FILTER(?a = ?b || ?c > 1 || NOT EXISTS {{ {inner} }}) "),
                6 => format!("BIND(STR(?a) AS ?d{}) ", self.below(1 << 30)),
                7 => "VALUES (?a ?b) { (<http://x/n1> UNDEF) (<http://x/n2> 2) } ".to_string(),
                8 => format!("GRAPH ?g {{ {inner} }} "),
                9 => format!("FILTER NOT EXISTS {{ {inner} }} "),
                10 => format!(
                    "FILTER EXISTS {{ {} OPTIONAL {{ {inner} }} }} ",
                    self.triples()
                ),
                11 => {
                    let (one, two) = (self.triples(), self.triples());
                    format!("FILTER(EXISTS {{ {one} }} || (?a = ?b && EXISTS {{ {two} }})) ")
                }
                _ => format!("{{ SELECT DISTINCT ?a ?c WHERE {{ {inner} }} }} "),
            });
        }
        out
    }

    /// A query, and whether its answer has an order.
    fn query(&mut self) -> (String, bool) {
        let depth = self.below(3);
        let group = self.group(depth);
        match self.below(5) {
            0 => (format!("SELECT DISTINCT ?a ?b WHERE {{ {group} }}"), false),
            1 => (
                format!(
                    "SELECT ?a (COUNT(*) AS ?n) (COUNT(DISTINCT ?b) AS ?m) (SUM(?c) AS ?s) \
                     (AVG(?c) AS ?v) (MIN(?b) AS ?l) (MAX(?c) AS ?h) WHERE {{ {group} }} GROUP BY ?a"
                ),
                false,
            ),
            2 => (
                format!("SELECT (COUNT(*) AS ?n) (SUM(?c) AS ?s) WHERE {{ {group} }}"),
                false,
            ),
            3 => (
                format!("SELECT ?a ?b ?c WHERE {{ {group} }} ORDER BY ?a DESC(?b) ?c"),
                true,
            ),
            _ => (format!("SELECT * WHERE {{ {group} }}"), false),
        }
    }
}

fn pattern_of(text: &str) -> GraphPattern {
    match parse_query(text) {
        Ok(Query::Select { pattern, .. }) => pattern,
        other => panic!("{text}: {other:?}"),
    }
}

fn forms(rows: &[Solution]) -> Vec<String> {
    rows.iter().map(canonical_solution).collect()
}

/// Queries of one kind each, with whether the answer has an order.
fn kinds(draw: &mut Draw) -> [(&'static str, String, bool); 16] {
    let predicate = |draw: &mut Draw| format!("<http://x/p{}>", draw.below(3));
    let (one, two) = (predicate(draw), predicate(draw));
    let node = format!("<http://x/n{}>", draw.below(6));
    let query = |group: String| format!("SELECT * WHERE {{ {group} }}");
    let pair = format!("?a {one} ?b . ?b {two} ?c .");
    [
        ("a single pattern", query(format!("?a {one} ?b")), false),
        ("a join", query(pair.clone()), false),
        (
            "OPTIONAL",
            query(format!("?a {one} ?b OPTIONAL {{ ?b {two} ?c }}")),
            false,
        ),
        (
            "FILTER",
            query(format!("?a {one} ?b FILTER(?b >= 1 || ?a = {node})")),
            false,
        ),
        ("a path", query(format!("?a ({one}|^{two})+ ?b")), false),
        (
            "an aggregate",
            format!(
                "SELECT ?a (COUNT(?b) AS ?n) (MAX(?b) AS ?m) WHERE {{ ?a {one} ?b }} GROUP BY ?a"
            ),
            false,
        ),
        ("GRAPH", query(format!("GRAPH ?g {{ {pair} }}")), false),
        (
            "UNION",
            query(format!("{{ ?a {one} ?b }} UNION {{ ?a {two} {node} }}")),
            false,
        ),
        (
            "MINUS",
            query(format!("?a {one} ?b MINUS {{ ?a {two} {node} }}")),
            false,
        ),
        (
            "EXISTS",
            query(format!("?a {one} ?b FILTER EXISTS {{ ?b {two} ?c }}")),
            false,
        ),
        (
            "NOT EXISTS",
            query(format!(
                "?a {one} ?b FILTER NOT EXISTS {{ ?a {two} {node} }}"
            )),
            false,
        ),
        (
            "OPTIONAL in a FILTER",
            query(format!(
                "?a {one} ?b FILTER EXISTS {{ ?a {two} ?c OPTIONAL {{ ?c {one} ?b }} }}"
            )),
            false,
        ),
        (
            "two similar patterns",
            query(format!(
                "?a {one} ?b FILTER(EXISTS {{ ?a {two} {node} }} || EXISTS {{ ?a {one} {node} }})"
            )),
            false,
        ),
        (
            "a sub-SELECT",
            query(format!(
                "?a {one} ?b {{ SELECT ?a (COUNT(?c) AS ?n) WHERE {{ ?a {two} ?c }} GROUP BY ?a }}"
            )),
            false,
        ),
        (
            "DISTINCT",
            format!("SELECT DISTINCT ?a WHERE {{ {pair} }}"),
            false,
        ),
        (
            "ORDER BY",
            format!("SELECT ?b WHERE {{ ?a {one} ?b }} ORDER BY ?b"),
            true,
        ),
    ]
}

/// Writes the answer of each case for the comparison with another build.
struct Answers(Option<std::fs::File>);

impl Answers {
    fn asked() -> Self {
        let path = std::env::var_os("SPARQL_TEST_ANSWERS");
        Self(path.map(|path| std::fs::File::create(path).unwrap()))
    }

    fn write(&mut self, case: &str, text: &str, ordered: bool, rows: &[Solution]) {
        use std::io::Write;
        let Some(file) = &mut self.0 else { return };
        let mut rows = forms(rows);
        if !ordered {
            rows.sort_unstable();
        }
        writeln!(file, "{case}\t{text}\t{rows:?}").unwrap();
    }
}

/// The solutions of `text` over `view`, and over `other` as a named graph: those of the lists,
/// which the flow gives as well, over whole views and over parts. `case` says how to draw them
/// again.
fn agreed(
    case: &str,
    (text, ordered): (&str, bool),
    (view, other): (&GraphView, &GraphView),
) -> Vec<Solution> {
    let ds = Dataset::new(view, vec![("http://x/g".to_string(), other)]).within(u64::MAX);
    let pattern = pattern_of(text);
    let sorted = |mut forms: Vec<String>| {
        if !ordered {
            forms.sort_unstable();
        }
        forms
    };
    let expected = in_ctx(&ds, Existing::by_lists(), |ctx| {
        lists::eval_pattern(ctx, &pattern).unwrap()
    });
    with_ctx(&ds, |ctx| {
        let (got, share) = solutions_of(ctx, "a test", &pattern).unwrap();
        drop(share);
        let expected_forms = sorted(forms(&expected));
        assert_eq!(sorted(forms(&got)), expected_forms, "{case}: {text}");
        // What an `EXISTS` found is kept until the end of its query.
        assert!(
            ctx.budget.now() == 0 || text.contains("EXISTS"),
            "{case}: {text}"
        );
        // A limited query answers so many of the same solutions.
        for limit in [1, 3] {
            let limited = pattern_of(&format!("SELECT * WHERE {{ {{ {text} }} }} LIMIT {limit}"));
            let (some, _share) = solutions_of(ctx, "a test", &limited).unwrap();
            assert_eq!(some.len(), expected.len().min(limit), "{case}: {text}");
            let some = forms(&some);
            let known = some.iter().all(|form| expected_forms.contains(form));
            assert!(known, "{case}: {text}");
        }
    });
    let (parts, others) = (Split::of(view, 3), Split::of(other, 2));
    let ds = Dataset::new(view, Vec::new())
        .within(u64::MAX)
        .reading(&parts)
        .with_named("http://x/g".to_string(), &others);
    let split = with_ctx(&ds, |ctx| {
        let rows = solutions_of(ctx, "a test", &pattern);
        rows.map(|(rows, _share)| forms(&rows)).unwrap()
    });
    assert_eq!(
        sorted(split),
        sorted(forms(&expected)),
        "{case}, in parts: {text}"
    );
    expected
}

// spec: MEDULLA-FEDERATED-QUERY-R768.4
#[test]
fn the_flow_gives_the_solutions_of_the_lists() {
    // A longer run with other graphs and queries names its first seed and its rounds.
    let given = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let first = given("SPARQL_TEST_SEED").unwrap_or(11);
    let rounds = given("SPARQL_TEST_ROUNDS").unwrap_or(1_500).max(1_500);
    let (mut answers, mut full) = (0, 0);
    let mut of_kind = std::collections::BTreeMap::new();
    let mut written = Answers::asked();
    for round in 0..rounds {
        let seed = first.wrapping_add(round);
        let mut draw = Draw(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let case = format!("SPARQL_TEST_SEED={seed}");
        let (view, other) = (draw.view(), draw.view());
        let (text, ordered) = draw.query();
        let found = agreed(&case, (&text, ordered), (&view, &other));
        written.write(&case, &text, ordered, &found);
        let found = found.len();
        answers += usize::from(found > 0);
        full += found;
        if round % 10 == 0 {
            for (kind, text, ordered) in kinds(&mut draw) {
                let found = agreed(&case, (&text, ordered), (&view, &other));
                written.write(&case, &text, ordered, &found);
                *of_kind.entry(kind).or_insert(0) += usize::from(!found.is_empty());
            }
        }
    }
    let (rounds, each) = (rounds as usize, rounds.div_ceil(10) as usize);
    println!("{answers} answers, {full} solutions, of {each} for each kind: {of_kind:?}");
    assert!(
        2 * answers > rounds * 4 / 5 && full > 6 * rounds,
        "{answers} answers, {full} solutions"
    );
    assert!(
        of_kind.values().all(|found| 3 * *found > each),
        "{of_kind:?}"
    );
}

/// The second pattern lies where the first one was.
// spec: MEDULLA-FEDERATED-QUERY-R768.4
#[test]
fn an_exists_is_not_answered_with_what_another_pattern_found() {
    let view = Draw(3).view();
    let ds = Dataset::new(&view, Vec::new());
    with_ctx(&ds, |ctx| {
        let mut pattern = pattern_of("SELECT * WHERE { ?a ?p ?b }");
        assert!(!existing(ctx, &pattern).unwrap().is_empty());
        pattern = pattern_of("SELECT * WHERE { ?a <http://x/nothing> ?b }");
        assert!(existing(ctx, &pattern).unwrap().is_empty());
    });
}

fn wide_view(nodes: usize) -> GraphView {
    let text: String = (0..nodes)
        .map(|at| format!("<http://x/n{at}> <http://x/p> <http://x/n{}> .\n", at + 1))
        .collect();
    let core = GraphCore::new();
    let triples = crate::mapping::parse_turtle(&text).unwrap();
    let mut iris = crate::mapping::IriStore::default();
    crate::mapping::load_triples(&core, &mut iris, "__commons__", triples).unwrap();
    core.analysis_snapshot()
}

// spec: MEDULLA-FEDERATED-QUERY-R768.4
#[test]
fn a_step_above_the_budget_is_refused_by_name() {
    let view = wide_view(3_000);
    let ds = Dataset::new(&view, Vec::new()).within(100_000);
    let ask = |text: &str| execute(&ds, text, &Projection::raw(), None);
    for (step, text) in [
        (
            "DISTINCT",
            "SELECT (COUNT(*) AS ?n) WHERE { SELECT DISTINCT ?a WHERE { ?a ?p ?b } }",
        ),
        (
            "GROUP BY",
            "ASK { SELECT ?a (COUNT(*) AS ?n) WHERE { ?a ?p ?b } GROUP BY ?a }",
        ),
        (
            "GROUP BY",
            "ASK { SELECT (COUNT(DISTINCT ?a) AS ?n) WHERE { ?a ?p ?b } }",
        ),
        (
            "ORDER BY",
            "ASK { SELECT ?a WHERE { ?a ?p ?b } ORDER BY ?a }",
        ),
        (
            "one side of a join",
            "ASK { ?a <http://x/p> ?b . ?b <http://x/p> ?c }",
        ),
        (
            "one side of a join",
            "ASK { ?a ?p ?b OPTIONAL { ?b ?q ?c } }",
        ),
        (
            "the right side of MINUS",
            "ASK { ?a ?p ?b MINUS { ?b ?q ?c } }",
        ),
        ("a property path", "ASK { ?a <http://x/p>+ ?b }"),
        ("EXISTS", "ASK { ?a ?p ?b FILTER NOT EXISTS { ?b ?q ?c } }"),
        ("the answer", "SELECT ?a WHERE { ?a ?p ?b }"),
    ] {
        let refusal = ask(text).unwrap_err();
        assert_eq!(
            refusal,
            format!(
                "{READ_TOO_LARGE}: {step} would take the memory of this query above 100000 bytes \
                 (setting {READ_MAX_SETTING})"
            ),
            "{text}"
        );
    }
    // What holds nothing answers in the same budget.
    let count = ask("SELECT (COUNT(*) AS ?n) WHERE { ?a ?p ?b FILTER(?a != ?b) }").unwrap();
    let rows = count.into_table().solutions;
    assert_eq!(rows[0].get("n"), Some(&Binding::integer(3_000)));
    let some = ask("SELECT ?a WHERE { ?a ?p ?b } OFFSET 2000 LIMIT 5").unwrap();
    assert_eq!(some.into_table().solutions.len(), 5);
    assert!(matches!(
        ask("ASK { ?a ?p ?b }"),
        Ok(QueryOutcome::Boolean(true))
    ));
}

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
        let view = GraphView::default();
        let ds = Dataset::new(&view, Vec::new());
        let joined = with_ctx(&ds, |ctx| list_join(ctx, &l, r.clone())).unwrap();
        assert_eq!(joined, nested, "round {round}");
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[test]
fn a_query_ends_soon_after_its_request() {
    let mut view = GraphView::default();
    for at in 0..400 {
        let row = serde_json::json!({ "name": format!("n{at}") });
        let row = rmp_serde::to_vec_named(&row).unwrap();
        view.node_properties
            .insert(format!("urn:n{at}"), Arc::new(row));
    }
    let queries = [
        // 25.6 billion solutions.
        "SELECT (COUNT(*) AS ?n) WHERE { ?a <name> ?x . ?b <name> ?y . ?c <name> ?z . ?d <name> ?w }",
        "SELECT (COUNT(*) AS ?n) WHERE { ?a <name> ?x . ?b <name> ?y . ?c <name> ?z \
         OPTIONAL { ?d <name> ?w FILTER(?w = 'nobody') } }",
    ];
    for text in queries {
        let ended = medulla_semantic_index::interrupt::scoped(
            || true,
            || {
                execute(
                    &Dataset::new(&view, Vec::new()),
                    text,
                    &Projection::raw(),
                    None,
                )
            },
        );
        assert!(ended.is_err(), "{text}");
    }
}
