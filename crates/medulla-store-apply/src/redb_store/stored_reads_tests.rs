//! What a question reads of the stored rows, and that all its pages see one state
//! (MEDULLA-FEDERATED-QUERY-R770.1).

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::redb_store::store_control::{commit_ops, DrainInput};
use medulla_protocol_types::protocol::Method;
use medulla_store::redb_store::segments::reads::{Count, Link, Links};
use medulla_store::redb_store::shard::Shard;
use medulla_store::redb_store::{temp_path, DurableCrypto, StoredRows};

const GRAPH: &str = "read_graph";

fn row(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).expect("a row")
}

fn node(id: &str, kind: &str) -> Method {
    Method::AddNode {
        node_id: id.to_owned(),
        properties_msgpack: row(serde_json::json!({ "type": kind, "at": id.len() })),
    }
}

fn edge(source: &str, target: &str) -> Method {
    Method::AddEdge {
        source_id: source.to_owned(),
        target_id: target.to_owned(),
        properties_msgpack: row(serde_json::json!({ "relationship": "NEXT" })),
    }
}

fn commit(shard: &Shard, id: &str, methods: Vec<Method>) {
    let ops = methods.into_iter().map(|method| (GRAPH.to_owned(), method));
    commit_ops(
        shard,
        DrainInput {
            ops: &mut ops.collect(),
            raft_log_ops: &mut Vec::new(),
            write_counts: &mut Vec::new(),
            drain_id: id,
            committed_at_ms: 1,
        },
        DurableCrypto::none(),
        #[cfg(feature = "security")]
        &mut medulla_store::redb_store::AuditTailCache::new(),
    )
    .expect("the rows are stored");
}

fn open(shard: &Shard) -> StoredRows {
    let read = shard
        .read(&shard.graph(GRAPH).expect("the graph"))
        .expect("a read");
    StoredRows::open(&read, DurableCrypto::none()).expect("the rows")
}

fn all(rows: &StoredRows, which: Links, page: usize) -> Vec<Link> {
    let mut found: Vec<Link> = Vec::new();
    loop {
        let next = rows.links(which, found.last(), page).expect("a page");
        let whole = next.len() == page;
        found.extend(next);
        if !whole {
            return found;
        }
    }
}

/// The same edges come in each of the three orders, in pages of each size, and the counts say how
/// many there are.
// spec: MEDULLA-FEDERATED-QUERY-R770.1
#[test]
fn each_order_gives_the_same_edges_and_the_counts_agree() {
    let path = temp_path("medulla-reads", "orders");
    let shard = Shard::open(&path).expect("open");
    let id = |n: usize| format!("n{n}");
    let mut first = Vec::new();
    for n in 0..40 {
        first.push(node(&id(n), if n % 2 == 0 { "Even" } else { "Odd" }));
        first.push(edge(&id(n), &id(n / 3)));
        first.push(edge(&id(n), &id(n / 3)));
    }
    commit(&shard, "first", first);
    let rows = open(&shard);
    let next = rows.symbol("NEXT").expect("read").expect("the relation");
    let edges = all(&rows, Links::Of(next), 7);
    assert_eq!(edges, all(&rows, Links::Of(next), 1000));
    let as_set = |edges: Vec<Link>| edges.into_iter().collect::<BTreeSet<_>>();
    let (mut out, mut back) = (Vec::new(), Vec::new());
    for n in 0..40 {
        let node = rows.number(&id(n)).expect("read").expect("a node");
        assert_eq!(rows.id(node).expect("read"), id(n));
        out.extend(all(&rows, Links::From(node, Some(next)), 1));
        back.extend(all(&rows, Links::To(node, None), 3));
    }
    assert_eq!(as_set(edges.clone()), as_set(out));
    assert_eq!(as_set(edges.clone()), as_set(back));
    let counts = rows.counts().expect("read");
    assert!(counts.contains(&Count::Relation(next, edges.len() as u64)));
    let odd = serde_json::json!("Odd");
    let kind = rows.symbol("type").expect("read").expect("the property");
    let odds = rows.nodes_with(kind, &odd, None, 1000).expect("read");
    let sum: u64 = counts
        .iter()
        .filter_map(|count| match count {
            Count::Type(symbol, _, number)
                if rows.symbol_text(*symbol).is_ok_and(|text| text == "Odd") =>
            {
                Some(*number)
            }
            _ => None,
        })
        .sum();
    assert_eq!((odds.len() as u64, sum), (20, 20));
    let paged = rows.nodes_with(kind, &odd, Some(odds[4]), 3).expect("read");
    assert_eq!(paged, odds[5..8]);
    drop(shard);
    let _ = std::fs::remove_file(&path);
}

/// Two writers add to a relation and fold its parts while a reader goes through it in pages: the
/// reader sees the edges of the moment it opened, all of them and no other.
// spec: MEDULLA-FEDERATED-QUERY-R770.1
#[test]
fn a_reader_pages_through_one_state_beside_two_writers() {
    const EDGES: usize = 3000;
    let path = temp_path("medulla-reads", "beside");
    let shard = Shard::open(&path).expect("open");
    let first = (0..EDGES).flat_map(|n| {
        let (a, b) = (format!("a{n}"), format!("b{n}"));
        [node(&a, "End"), node(&b, "End"), edge(&a, &b)]
    });
    commit(&shard, "first", first.collect());
    let done = AtomicBool::new(false);
    // The engine has one thread that writes a shard, so the writers take turns.
    let turns = std::sync::Mutex::new(());
    std::thread::scope(|scope| {
        for writer in ["x", "y"] {
            let (shard, done, turns) = (&shard, &done, &turns);
            scope.spawn(move || {
                for turn in 0.. {
                    if done.load(Ordering::Relaxed) {
                        return;
                    }
                    let new = |n| format!("{writer}{turn}-{n}");
                    let ends = (0..=50).map(|n| node(&new(n), "End"));
                    let more = ends.chain((0..50).map(|n| edge(&new(n), &new(n + 1))));
                    let more = more.collect();
                    let _turn = turns.lock().expect("a turn");
                    commit(shard, &format!("{writer}{turn}"), more);
                }
            });
        }
        for _ in 0..5 {
            let rows = open(&shard);
            let next = rows.symbol("NEXT").expect("read").expect("the relation");
            let counted = rows.counts().expect("read");
            let edges = all(&rows, Links::Of(next), 64);
            let number = edges.len() as u64;
            assert!(counted.contains(&Count::Relation(next, number)), "{number}");
            assert!(edges.windows(2).all(|two| two[0] != two[1]));
        }
        done.store(true, Ordering::Relaxed);
    });
    drop(shard);
    let _ = std::fs::remove_file(&path);
}

const KILLED: &str = "MEDULLA_STORED_ROWS_KILL_CHILD";
const KILLS: u64 = 60;

/// Write `n` of the kill test: it replaces a row and changes with whom it is shared, adds a node
/// with an edge, and takes an older node away with its edges.
fn write(n: u64) -> Vec<Method> {
    let shared = |id: String, with: u64| Method::AddNode {
        node_id: id,
        properties_msgpack: row(serde_json::json!({
            "type": format!("Kind{}", n % 3), "at": n, "_grants": [format!("person{with}")],
        })),
    };
    let hub = format!("hub{}", n % 23);
    let mut methods = vec![
        shared(hub.clone(), n % 5),
        shared(format!("item{n}"), n % 7),
        edge(&format!("item{n}"), &hub),
        node("clock", &format!("At{n}")),
    ];
    if n > 40 && n % 3 == 0 {
        methods.push(Method::RemoveNode {
            node_id: format!("item{}", n - 40),
        });
    }
    methods
}

/// How many writes the store holds.
fn written(shard: &Shard) -> u64 {
    let clock = open(shard).get("clock").expect("read").expect("a write");
    let clock: serde_json::Value = rmp_serde::from_slice(&clock).expect("the clock");
    let last = clock["type"].as_str().and_then(|at| at.strip_prefix("At"));
    1 + last
        .and_then(|at| at.parse::<u64>().ok())
        .expect("a number")
}

/// Every node, every edge and every count of a store, a repeated one as often as it comes.
fn told(shard: &Shard) -> Vec<String> {
    let rows = open(shard);
    let mut told = Vec::new();
    let mut from = String::new();
    loop {
        let page = rows.next(&from, 100).expect("nodes");
        for (id, content) in &page {
            let content = content.as_ref().expect("a row");
            let content: serde_json::Value = rmp_serde::from_slice(content).expect("a row");
            told.push(format!("node {id} {content}"));
        }
        match page.last() {
            Some((id, _)) if page.len() == 100 => from = format!("{id}\0"),
            _ => break,
        }
    }
    rows.each_edge(|source, target, edge| {
        told.push(format!("edge {source} {target} {}", edge.ordinal));
        Ok(())
    })
    .expect("edges");
    let text = |symbol| rows.symbol_text(symbol).expect("a symbol");
    let label =
        |label| String::from_utf8_lossy(&rows.label_keys(label).expect("keys")).into_owned();
    for count in rows.counts().expect("counts") {
        told.push(match count {
            Count::Nodes(of, n) => format!("nodes {} {n}", label(of)),
            Count::Edges(of, n) => format!("edges {} {n}", label(of)),
            Count::Type(kind, of, n) => format!("type {} {} {n}", text(kind), label(of)),
            Count::Relation(relation, n) => format!("relation {} {n}", text(relation)),
            Count::Values(property, form, n) => format!("values {} {form} {n}", text(property)),
        });
    }
    told.sort();
    told
}

/// Child half of the test below: it writes until it is killed and says which write is durable.
#[test]
fn stored_rows_kill_child() {
    let Ok(path) = std::env::var(KILLED) else {
        return;
    };
    let shard = Shard::open(std::path::Path::new(&path)).expect("open");
    for n in written(&shard).. {
        commit(&shard, &format!("write{n}"), write(n));
        println!("durable {n}");
    }
}

/// A process that is killed 60 times at any moment, also while it folds the pieces of a part,
/// loses no write it answered and leaves none twice: rows, edges and the counts of each label are
/// those of a store that was never killed.
// spec: MEDULLA-FEDERATED-QUERY-R768.7
#[test]
fn a_store_killed_sixty_times_holds_each_write_once() {
    use std::io::{BufRead as _, BufReader};

    let path = temp_path("medulla-reads", "killed");
    commit(&Shard::open(&path).expect("open"), "write0", write(0));
    let mut answered = None;
    for kill in 0..KILLS {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--nocapture", "--exact"])
            .arg("redb_store::stored_reads_tests::stored_rows_kill_child")
            .env(KILLED, &path)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("a child");
        let mut said = BufReader::new(child.stdout.take().expect("its words")).lines();
        let durable = |line: &str| line.rsplit_once("durable ")?.1.parse::<u64>().ok();
        let first = said
            .by_ref()
            .find_map(|line| durable(&line.expect("a line")));
        assert!(first.is_some(), "the child of kill {kill} wrote nothing");
        std::thread::sleep(std::time::Duration::from_micros(kill * 70_919 % 250_000));
        child.kill().expect("the kill");
        child.wait().expect("its end");
        let rest = said.map_while(Result::ok);
        answered = rest.filter_map(|line| durable(&line)).last().or(first);
    }
    let killed = Shard::open(&path).expect("the store opens");
    let writes = written(&killed);
    let answered = answered.expect("answered writes");
    assert!(
        (answered + 1..=answered + 2).contains(&writes),
        "{answered} {writes}"
    );
    assert!(writes > 8 * KILLS, "too few writes to fold: {writes}");

    let whole = temp_path("medulla-reads", "whole");
    let never_killed = Shard::open(&whole).expect("open");
    for n in 0..writes {
        commit(&never_killed, &format!("write{n}"), write(n));
    }
    let (found, expected) = (told(&killed), told(&never_killed));
    let differs = found
        .iter()
        .zip(&expected)
        .find(|(found, expected)| found != expected);
    assert_eq!((found.len(), differs), (expected.len(), None));
    drop((killed, never_killed));
    for path in [path, whole] {
        let _ = std::fs::remove_file(path);
    }
}
