use std::collections::BTreeMap;

use medulla_server_api_knob_config::ruled_graph::{authority, random_graph};
use medulla_store::stored_graph::Run;

use super::*;

/// The rows of a graph in the order the store has them.
struct Held {
    version: u64,
    nodes: BTreeMap<String, Vec<u8>>,
    edges: BTreeMap<(String, String), Vec<Vec<u8>>>,
    /// Rows a read by id does not find, for the test that a missing rule is seen.
    lost: BTreeSet<String>,
}

impl Held {
    fn of(core: &GraphCore) -> Self {
        let view = core.analysis_snapshot();
        let nodes = view.node_properties.iter();
        let edges = view.edge_properties.iter();
        let row = |row: &Arc<Vec<u8>>| row.to_vec();
        Self {
            version: core.version(),
            nodes: nodes.map(|(id, held)| (id.clone(), row(held))).collect(),
            edges: edges
                .map(|(pair, rows)| (pair.clone(), rows.iter().map(row).collect()))
                .collect(),
            lost: BTreeSet::new(),
        }
    }
}

fn run<R>(rows: impl Iterator<Item = R>, bytes: usize) -> Run<R> {
    // A byte stands for a row here, so that parts are small.
    let mut rows = rows.peekable();
    let taken = rows.by_ref().take(bytes).collect();
    Run {
        rows: taken,
        more: rows.peek().is_some(),
    }
}

impl StoredGraph for Held {
    fn version(&self) -> u64 {
        self.version
    }

    fn incarnation(&self) -> &str {
        "one"
    }

    fn node(&self, id: &str) -> Result<Option<Vec<u8>>, String> {
        let row = self.nodes.get(id).filter(|_| !self.lost.contains(id));
        Ok(row.cloned())
    }

    fn pair(&self, source: &str, target: &str) -> Result<Vec<Vec<u8>>, String> {
        let pair = (source.to_string(), target.to_string());
        Ok(self.edges.get(&pair).cloned().unwrap_or_default())
    }

    fn nodes(&self, from: &str, behind: bool, bytes: usize) -> Result<Run<StoredNode>, String> {
        let rows = self.nodes.range(from.to_string()..);
        let rows = rows.filter(|(id, _)| !behind || id.as_str() != from);
        Ok(run(rows.map(|(id, row)| (id.clone(), row.clone())), bytes))
    }

    fn edges(
        &self,
        from: &str,
        after: Option<&str>,
        only: bool,
        bytes: usize,
    ) -> Result<Run<StoredPair>, String> {
        let start = (from.to_string(), after.unwrap_or("").to_string());
        let rows = self.edges.range(start..).filter(|((source, target), _)| {
            (!only || source == from) && !(source == from && Some(target.as_str()) == after)
        });
        let rows = rows.map(|((from, to), rows)| (from.clone(), to.clone(), rows.clone()));
        Ok(run(rows, bytes))
    }
}

const READERS: [(&str, &[&str]); 5] = [
    ("alice", &["kg:read"]),
    ("alice", &["kg:read", "marking:pii"]),
    ("bob", &["kg:read", "marking:pii", "marking:gold"]),
    ("etl", &["kg:read"]),
    ("etl", &["kg:read", "marking:pii", "marking:gold"]),
];

fn reader(agent: &str, scopes: &[&str]) -> Reader {
    Reader {
        caller: agent.to_string(),
        rls: Arc::default(),
        authority: Some(authority(agent, scopes)),
    }
}

/// The rows of a view, without what only the memory has.
type Picture = (
    BTreeMap<String, Vec<u8>>,
    BTreeMap<(String, String), Vec<Vec<u8>>>,
);

fn picture(view: &GraphView) -> Picture {
    let nodes = view.node_properties.iter();
    let edges = view.edge_properties.iter();
    (
        nodes.map(|(id, row)| (id.clone(), row.to_vec())).collect(),
        edges
            .map(|(pair, rows)| {
                let mut rows: Vec<Vec<u8>> = rows.iter().map(|row| row.to_vec()).collect();
                rows.sort_unstable();
                (pair.clone(), rows)
            })
            .collect(),
    )
}

/// Everything `source` hands over. No row comes twice.
fn together(source: &StoredSource<'_>, nodes: Option<&[String]>) -> Picture {
    let mut all = Picture::default();
    source
        .each(nodes, &mut |part| {
            let (nodes, edges) = picture(part);
            for (id, row) in nodes {
                assert!(all.0.insert(id.clone(), row).is_none(), "{id} came twice");
            }
            for (pair, rows) in edges {
                let twice = all.1.insert(pair.clone(), rows).is_some();
                assert!(!twice, "{pair:?} came twice");
            }
            ControlFlow::Continue(())
        })
        .unwrap();
    all
}

/// The source over `graphs` for a reader; a graph is read from its rows or from its view.
fn source<'r>(
    graphs: &[(&Arc<GraphCore>, Option<&'r Held>)],
    reader: &Reader,
    part_rows: usize,
) -> StoredSource<'r> {
    RIGHT_ROWS.lock().unwrap().clear();
    let wanted = graphs
        .iter()
        .enumerate()
        .map(|(at, (core, held))| match held {
            Some(held) => {
                // The kept rights are found by the name of a graph, and no two graphs share one.
                let name = format!("{at} {:p}", Arc::as_ptr(core));
                let rights = right_rows(&name, *held, || right_ids(core)).unwrap();
                Wanted::Stored(*held, rights, core.schema_node_ids(), 1)
            }
            None => Wanted::View(reader.view_of(core).0),
        });
    let mut source = StoredSource::open(wanted.collect(), reader.clone()).unwrap();
    source.part_bytes = part_rows;
    source
}

// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[test]
fn the_parts_of_the_store_are_the_view_of_each_reader() {
    let (mut hidden, mut seen) = (0, 0);
    for seed in 0..60 {
        let core = random_graph(seed);
        let held = Held::of(&core);
        for (agent, scopes) in READERS {
            let reader = reader(agent, scopes);
            let view = picture(&reader.view_of(&core).0);
            for part_rows in [1, 7, 1_000] {
                let source = source(&[(&core, Some(&held))], &reader, part_rows);
                let told = format!("seed {seed}, {agent} with {scopes:?} by {part_rows}");
                assert_eq!(together(&source, None), view, "{told}");
                let some = ["node-1", "node-7", "steward", "nothing"].map(str::to_string);
                let (nodes, edges) = together(&source, Some(&some));
                for id in &some {
                    assert_eq!(nodes.get(id), view.0.get(id), "{told}: {id}");
                }
                let leaving = view.1.keys().filter(|(from, _)| some.contains(from));
                assert!(leaving.eq(edges.keys()), "{told}");
            }
            hidden += held.nodes.len() - view.0.len();
            seen += view.0.len();
        }
    }
    assert!(
        hidden > 1_000 && seen > 1_000,
        "{hidden} hidden, {seen} seen"
    );
}

/// The rows that the rules asked for while `held` was read in parts, that the graph has and that
/// were not beside the part.
fn not_given(core: &Arc<GraphCore>, held: &Held, reader: &Reader) -> BTreeSet<String> {
    use medulla_graph_core::graph::rows_beside;
    rows_beside::missed();
    let source = source(&[(core, Some(held))], reader, 1);
    let all = together(&source, None);
    let ids: Vec<String> = all.0.keys().cloned().collect();
    let _ = together(&source, Some(&ids));
    let mut missed = rows_beside::missed();
    missed.retain(|id| held.nodes.contains_key(id));
    missed
}

// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[test]
fn no_rule_asks_for_a_row_that_was_not_put_beside_the_part() {
    let mut noted = 0;
    for seed in 0..60 {
        let core = random_graph(seed);
        let held = Held::of(&core);
        let mut lost = Held::of(&core);
        lost.lost = lost.nodes.keys().cloned().collect();
        for (agent, scopes) in READERS {
            let reader = reader(agent, scopes);
            let missed = not_given(&core, &held, &reader);
            assert!(missed.is_empty(), "seed {seed}, {agent}: {missed:?}");
            noted += not_given(&core, &lost, &reader).len();
        }
    }
    assert!(noted > 0, "a row that is not given has to be noted");
}

/// A rule finds another row through `row_beside` or `has_beside` alone, so that the test above
/// sees each of these questions.
// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[test]
fn a_rule_asks_for_another_row_in_one_way() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for file in [
        "medulla-graph-core/src/rls.rs",
        "medulla-graph-core/src/row_markings.rs",
        "medulla-isolation/src/isolation/access_policy.rs",
        "medulla-isolation/src/isolation/policy_lease.rs",
        "medulla-isolation/src/isolation/principal_rows.rs",
        "medulla-isolation/src/isolation/steward_rows.rs",
        "medulla-server-api-knob-config/src/read_scope.rs",
    ] {
        let text = std::fs::read_to_string(crates.join(file)).unwrap();
        let rules = text.split("#[cfg(test)]\nmod ").next().unwrap();
        let rules: String = rules.split_whitespace().collect();
        for (of, own) in [
            ("view.node_properties.get(", "id)"),
            ("view.node_row_object(", "id)"),
        ] {
            for (at, _) in rules.match_indices(of) {
                let asked = &rules[at + of.len()..];
                assert!(
                    asked.starts_with(own),
                    "{file} asks for another row past `row_beside`: {of}{}",
                    asked.chars().take(30).collect::<String>()
                );
            }
        }
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[test]
fn the_right_rows_found_in_memory_are_those_of_a_search_of_the_store() {
    let mut found = 0;
    for seed in 0..60 {
        let core = random_graph(seed);
        let held = Held::of(&core);
        let read = |name: &str, ids: Option<Vec<String>>| right_rows(name, &held, || ids).unwrap();
        let ids = right_ids(&core);
        assert!(ids.is_some(), "the graph holds every row");
        let (named, searched) = (
            read(&format!("named {seed}"), ids),
            read(&format!("searched {seed}"), None),
        );
        assert_eq!(named, searched, "seed {seed}");
        found += named.len();
    }
    assert!(found > 60, "{found} right rows");
}

// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[test]
fn joined_graphs_are_the_same_from_the_store_and_from_views() {
    for seed in 0..40 {
        let cores = [seed, seed + 1_000, seed + 2_000].map(random_graph);
        let held = [&cores[0], &cores[1], &cores[2]].map(|core| Held::of(core));
        for (agent, scopes) in READERS {
            let reader = reader(agent, scopes);
            let views = [&cores[0], &cores[1], &cores[2]].map(|core| reader.view_of(core).0);
            let views = views.iter().map(|view| &**view);
            let whole = picture(&medulla_rdf::sparql::merge_views(views));
            for stored in [[true; 3], [true, false, true], [false, true, false]] {
                let at = |n: usize| (&cores[n], stored[n].then_some(&held[n]));
                let source = source(&[at(0), at(1), at(2)], &reader, 9);
                assert_eq!(
                    together(&source, None),
                    whole,
                    "seed {seed}, {agent} with {scopes:?}, stored {stored:?}"
                );
            }
        }
    }
}

/// The comparison above says something: without one of the rows a rule asks for, the store and
/// the view differ.
// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[test]
fn a_rule_left_out_on_one_side_is_seen() {
    let mut differ = BTreeMap::from([("rights", 0), ("asked", 0), ("schema", 0)]);
    for seed in 0..60 {
        let core = random_graph(seed);
        let held = Held::of(&core);
        let mut lost = Held::of(&core);
        lost.lost = lost.nodes.keys().cloned().collect();
        for (agent, scopes) in READERS {
            let reader = reader(agent, scopes);
            let view = picture(&reader.view_of(&core).0);
            let mut without_rights = source(&[(&core, Some(&held))], &reader, 1);
            let mut without_schema = source(&[(&core, Some(&held))], &reader, 1);
            for place in &mut without_rights.places {
                if let Place::Stored(stored) = place {
                    stored.rights = Arc::default();
                }
            }
            for place in &mut without_schema.places {
                if let Place::Stored(stored) = place {
                    stored.schema.clear();
                }
            }
            let without_asked = source(&[(&core, Some(&lost))], &reader, 1);
            for (rule, source) in [
                ("rights", without_rights),
                ("asked", without_asked),
                ("schema", without_schema),
            ] {
                *differ.entry(rule).or_default() += usize::from(together(&source, None) != view);
            }
        }
    }
    println!("graphs and readers with another answer: {differ:?}");
    assert!(differ["rights"] > 0 && differ["asked"] > 0, "{differ:?}");
}

// spec: MEDULLA-FEDERATED-QUERY-R768.5
#[tokio::test]
async fn one_person_has_at_most_half_of_the_places() {
    let places = StorePlaces::new(4, std::time::Duration::from_millis(50));
    let alice = [
        places.take("alice".into()).await.unwrap(),
        places.take("alice".into()).await.unwrap(),
    ];
    let refused = places.take("alice".into()).await.unwrap_err();
    assert!(refused.starts_with("BUSY"), "{refused}");
    let bob = places.take("bob".into()).await.unwrap();
    let carol = places.take("carol".into()).await.unwrap();
    let refused = places.take("dave".into()).await.unwrap_err();
    assert!(refused.contains("sparql.store_reads"), "{refused}");
    drop(alice);
    let _again = places.take("alice".into()).await.unwrap();
    drop((bob, carol));
    let _dave = places.take("dave".into()).await.unwrap();
    let kept = places.persons.lock().unwrap().len();
    assert_eq!(kept, 2, "a person without a place is forgotten");
}
