//! Every write is compared with the rows built anew: what a graph is found by, its labels and its
//! counts are the same whichever way its rows came about (MEDULLA-FEDERATED-QUERY-R768.7).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::tables::PagesMut;
use super::*;

/// The three tables in memory.
#[derive(Default)]
struct Mem {
    blocks: BTreeMap<u64, Vec<u8>>,
    heads: BTreeMap<u64, Vec<u8>>,
    pieces: BTreeMap<(u64, u64), Vec<u8>>,
    /// How many blocks were read.
    reads: std::cell::Cell<usize>,
}

impl Pages for Mem {
    fn block(&self, id: u64) -> Result<Option<Vec<u8>>, Fault> {
        self.reads.set(self.reads.get() + 1);
        Ok(self.blocks.get(&id).cloned())
    }

    fn head(&self, part: u64) -> Result<Option<Vec<u8>>, Fault> {
        Ok(self.heads.get(&part).cloned())
    }

    fn pieces(
        &self,
        part: u64,
        mut show: impl FnMut(&[u8]) -> Result<(), Fault>,
    ) -> Result<(), Fault> {
        let mut of_part = self.pieces.range((part, 0)..=(part, u64::MAX));
        of_part.try_for_each(|(_, piece)| show(piece))
    }
}

impl PagesMut for &mut Mem {
    fn put_block(&mut self, id: u64, sealed: &[u8]) -> Result<(), Fault> {
        self.blocks.insert(id, sealed.to_vec());
        Ok(())
    }

    fn drop_block(&mut self, id: u64) -> Result<(), Fault> {
        self.blocks.remove(&id);
        Ok(())
    }

    fn put_head(&mut self, part: u64, head: &[u8]) -> Result<(), Fault> {
        self.heads.insert(part, head.to_vec());
        Ok(())
    }

    fn put_piece(&mut self, part: u64, number: u64, sealed: &[u8]) -> Result<(), Fault> {
        self.pieces.insert((part, number), sealed.to_vec());
        Ok(())
    }

    fn drop_pieces(&mut self, part: u64) -> Result<(), Fault> {
        self.pieces.retain(|(of, _), _| *of != part);
        Ok(())
    }
}

fn no_key() -> Cipher {
    Cipher::of(DurableCrypto::none())
}

/// One step of a write.
enum Step<'s> {
    Node(&'s str, Value),
    NoNode(&'s str),
    Edge(&'s str, &'s str, u32, Value),
    NoEdge(&'s str, &'s str, u32),
}

fn packed(row: &Value) -> Vec<u8> {
    rmp_serde::to_vec_named(row).unwrap()
}

#[derive(Default)]
struct Graph {
    mem: Mem,
    version: u64,
}

impl Graph {
    fn write<'s>(&mut self, steps: impl IntoIterator<Item = Step<'s>>) {
        self.version += 1;
        let (cipher, opened, mut written) = (no_key(), Mutex::default(), Written::default());
        let mut writing = Writing {
            stored: Tree {
                pages: &self.mem,
                cipher: &cipher,
                opened: &opened,
            },
            written: &mut written,
            version: self.version,
        };
        for step in steps {
            if let Step::Edge(a, b, ..) | Step::NoEdge(a, b, _) = &step {
                // What the write remembers of the ends is what the rows say.
                let numbers = [a, b].map(|id| rows::number_of(&writing, id).unwrap());
                let last = match numbers {
                    [Some(from), Some(to)] => rows::last_ordinal(&writing, from, to).unwrap(),
                    _ => None,
                };
                assert_eq!(writing.last_ordinal(a, b).unwrap(), last);
            }
            match step {
                Step::Node(id, row) => writing.put_node(id, &packed(&row), true),
                Step::NoNode(id) => writing.remove_node(id),
                Step::Edge(a, b, ordinal, row) => writing.put_edge(a, b, ordinal, &packed(&row)),
                Step::NoEdge(a, b, ordinal) => writing.remove_edge(a, b, ordinal),
            }
            .unwrap();
        }
        writing.settle().unwrap();
        let (changes, erased) = (std::mem::take(&mut written.changes), written.erased);
        self.tree_mut(&cipher, &opened, |tree| tree.write(changes, erased));
    }

    fn tree_mut(
        &mut self,
        cipher: &Cipher,
        opened: &Mutex<Opened>,
        run: impl FnOnce(&mut Tree<'_, &mut Mem>) -> Result<(), Fault>,
    ) {
        run(&mut Tree {
            pages: &mut self.mem,
            cipher,
            opened,
        })
        .unwrap();
    }

    fn fold(&mut self) {
        self.tree_mut(&no_key(), &Mutex::default(), |tree| tree.fold_all());
    }

    fn with<T>(&self, run: impl FnOnce(&Tree<'_, &Mem>) -> T) -> T {
        run(&Tree {
            pages: &&self.mem,
            cipher: &no_key(),
            opened: &Mutex::default(),
        })
    }

    /// Every entry, in words: numbers are given in the order of the writes and say nothing.
    fn told(&self) -> BTreeSet<String> {
        self.with(|tree| {
            let mut all = Vec::new();
            for family in keys::NEXT..=keys::CONTENTS {
                tree.each(&[family], &[], &mut |key, value| {
                    all.push((family, key.to_vec(), value.to_vec()));
                    Ok(true)
                })
                .unwrap();
            }
            let sorted = all
                .windows(2)
                .all(|two| (two[0].0, &two[0].1) < (two[1].0, &two[1].1));
            assert!(sorted, "an entry stands twice or out of its order");
            tell(&all)
        })
    }

    fn holds_bytes(&self, text: &str) -> bool {
        let rows = self.mem.blocks.values().chain(self.mem.heads.values());
        let mut rows = rows.chain(self.mem.pieces.values());
        rows.any(|row| row.windows(text.len()).any(|part| part == text.as_bytes()))
    }
}

fn number(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |number, byte| (number << 8) | u64::from(*byte))
}

fn tell(all: &[(u8, Vec<u8>, Vec<u8>)]) -> BTreeSet<String> {
    let of = |family| all.iter().filter(move |entry| entry.0 == family);
    let lossy = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let names: BTreeMap<u64, String> = of(keys::NAME)
        .map(|(_, id, node)| (number(node), lossy(id)))
        .collect();
    let texts: BTreeMap<u64, String> = of(keys::SYMBOL_TEXT)
        .map(|(_, at, text)| (number(at), lossy(text)))
        .collect();
    let mut labels: BTreeMap<u64, String> = of(keys::LABEL_KEYS)
        .map(|(_, at, keys)| (number(at), hex::encode(keys)))
        .collect();
    labels.insert(0, "none".into());
    let node = |bytes: &[u8]| &names[&number(bytes)];
    let text = |bytes: &[u8]| &texts[&number(bytes)];
    let label = |bytes: &[u8]| &labels[&number(bytes)];
    let small = |bytes: &[u8]| match bytes {
        [] => labels[&0].clone(),
        mut bytes => labels[&pack::take_number(&mut bytes).unwrap()].clone(),
    };
    let edge = |key: &[u8]| {
        let ordinal = keys::take_ordinal(&mut &key[14..]).unwrap();
        (
            node(&key[..5]),
            text(&key[5..9]),
            node(&key[9..14]),
            ordinal,
        )
    };
    let mut told = BTreeSet::new();
    for (family, key, value) in all {
        told.insert(match *family {
            keys::NEXT => continue,
            keys::SYMBOL => format!("symbol {} {}", lossy(key), text(value)),
            keys::SYMBOL_TEXT => format!("text {}", text(key)),
            keys::NAME => format!("name {}", lossy(key)),
            keys::ROW => {
                let row = rows::row(&Told(value), number(key)).unwrap().unwrap();
                assert_eq!(&row.id, node(key));
                let label = &labels[&u64::from(row.label)];
                format!("row {} {label} {:?}", row.id, row.properties)
            }
            keys::VALUE => {
                let (what, at) = key.split_at(key.len() - 5);
                format!("value {} {:?} {}", text(&what[..4]), &what[4..], node(at))
            }
            keys::OUT => {
                let mut rest = &value[..];
                pack::take_number(&mut rest).unwrap();
                let label = &labels[&pack::take_number(&mut rest).unwrap()];
                format!("out {:?} {label} {rest:?}", edge(key))
            }
            keys::IN => format!("in {:?} {}", edge(key), small(value)),
            keys::RELATION => {
                let key = [&key[4..9], &key[..4], &key[9..]].concat();
                format!("relation {:?} {}", edge(&key), small(value))
            }
            keys::LABEL => format!("label {} {}", hex::encode(key), label(value)),
            keys::LABEL_KEYS => format!("keys {}", label(key)),
            _ => {
                let what = match key[0] {
                    b'n' | b'e' => label(&key[1..5]).clone(),
                    b't' => format!("{} {}", text(&key[1..5]), label(&key[5..9])),
                    b'v' => format!("{} {}", text(&key[1..5]), key[5]),
                    _ => text(&key[1..5]).clone(),
                };
                let count = pack::take_number(&mut &value[..]).unwrap();
                format!("count {} {what} {count}", char::from(key[0]))
            }
        });
    }
    told
}

/// One stored value, whatever the key.
struct Told<'v>(&'v [u8]);

impl Entries for Told<'_> {
    fn get(&self, _: &[u8]) -> Result<Option<Vec<u8>>, Fault> {
        Ok(Some(self.0.to_vec()))
    }

    fn each(
        &self,
        _: &[u8],
        _: &[u8],
        _: &mut dyn FnMut(&[u8], &[u8]) -> Result<bool, Fault>,
    ) -> Result<(), Fault> {
        unreachable!("one value is read")
    }
}

struct Dice(u64);

impl Dice {
    fn below(&mut self, most: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % most
    }

    fn one<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len() as u64) as usize]
    }
}

type Model = (
    BTreeMap<String, Value>,
    BTreeMap<(String, String, u32), Value>,
);

fn some_row(dice: &mut Dice) -> Value {
    let mut row = serde_json::Map::new();
    row.insert("name".into(), json!(format!("n{}", dice.below(40))));
    if dice.below(8) > 0 {
        let kinds = [
            json!("Agent"),
            json!("Tool"),
            json!(["Agent", "Tool"]),
            json!(7),
        ];
        row.insert(
            (*dice.one(&["type", "node_type"])).into(),
            dice.one(&kinds).clone(),
        );
    }
    for _ in 0..dice.below(4) {
        let values = [
            json!(null),
            json!(true),
            json!(dice.below(1000)),
            json!(-3),
            json!(0.5),
            json!("x".repeat(dice.below(600) as usize)),
            json!(["a", "b", "a"]),
            json!({ "in": [1, 2] }),
        ];
        let name = *dice.one(&["text", "at", "tags", "_owner_id", "_visibility", "_grants"]);
        row.insert(name.into(), dice.one(&values).clone());
    }
    Value::Object(row)
}

fn some_edge(dice: &mut Dice) -> Value {
    let relation = *dice.one(&["USES", "HAS", "KNOWS"]);
    match dice.below(3) {
        0 => json!({ "type": relation }),
        1 => json!({ "type": relation, "weight": dice.below(9), "since": "2026" }),
        _ => json!({ "type": relation, "_owner_id": format!("p{}", dice.below(3)) }),
    }
}

fn anew(model: &Model) -> Graph {
    let mut graph = Graph::default();
    let nodes = model.0.iter().map(|(id, row)| Step::Node(id, row.clone()));
    let edges = model
        .1
        .iter()
        .map(|((a, b, n), row)| Step::Edge(a, b, *n, row.clone()));
    graph.write(nodes.chain(edges));
    graph
}

// spec: MEDULLA-FEDERATED-QUERY-R768.7
#[test]
fn every_way_of_writing_leaves_what_the_rows_built_anew_have() {
    for seed in 1..=12 {
        let mut dice = Dice(0x9e37_79b9_7f4a_7c15 ^ (seed << 20));
        let (mut graph, mut model) = (Graph::default(), Model::default());
        let ids: Vec<String> = (0..60).map(|n| format!("id-{n}\u{e9}{}", n % 7)).collect();
        for round in 0..120 {
            let mut steps = Vec::new();
            for _ in 0..=dice.below(if round % 10 == 0 { 200 } else { 6 }) {
                let (a, b) = (dice.one(&ids), dice.one(&ids));
                let ordinal = dice.below(3) as u32;
                let at = (a.clone(), b.clone(), ordinal);
                steps.push(match dice.below(10) {
                    0..4 => {
                        let row = some_row(&mut dice);
                        model.0.insert(a.clone(), row.clone());
                        Step::Node(a, row)
                    }
                    4 | 5 => {
                        model.0.remove(a);
                        Step::NoNode(a)
                    }
                    6..9 => {
                        let row = some_edge(&mut dice);
                        model.1.insert(at, row.clone());
                        Step::Edge(a, b, ordinal, row)
                    }
                    _ => {
                        model.1.remove(&at);
                        Step::NoEdge(a, b, ordinal)
                    }
                });
            }
            graph.write(steps);
            if round % 17 == 0 {
                graph.fold();
                assert!(graph.mem.pieces.is_empty(), "a fold leaves a piece");
            }
            if round % 5 == 0 {
                let (told, built) = (graph.told(), anew(&model).told());
                let other: Vec<_> = told.symmetric_difference(&built).take(4).collect();
                assert!(other.is_empty(), "seed {seed} round {round}: {other:#?}");
                pages_and_reads_agree(&graph, &model, &mut dice);
            }
        }
    }
}

fn pages_and_reads_agree(graph: &Graph, model: &Model, dice: &mut Dice) {
    let most = 1 + dice.below(9) as usize;
    let mut ids = Vec::new();
    loop {
        let from = ids.last().map_or(String::new(), |id| format!("{id}\0"));
        let page = graph.with(|tree| rows::next_nodes(tree, &from, most).unwrap());
        let whole = page.len() == most;
        for (id, row) in page {
            assert_eq!(row.unwrap(), packed(&model.0[&id]));
            ids.push(id);
        }
        if !whole {
            break;
        }
    }
    assert!(ids.iter().eq(model.0.keys()));
    let (mut edges, mut last): (BTreeMap<_, _>, Option<EdgeKey>) = Default::default();
    loop {
        let after = last.as_ref().map(|(a, b, n)| (a.as_str(), b.as_str(), *n));
        let page = graph.with(|tree| rows::next_edges(tree, after, most).unwrap());
        last = page
            .last()
            .map(|(a, b, edge)| (a.clone(), b.clone(), edge.ordinal));
        let whole = page.len() == most;
        for (a, b, edge) in page {
            let read: Value = rmp_serde::from_slice(&edge.properties).unwrap();
            assert!(
                edges.insert((a, b, edge.ordinal), read).is_none(),
                "an edge came twice"
            );
        }
        if !whole {
            break;
        }
    }
    assert_eq!(edges, model.1);
}

// spec: MEDULLA-FEDERATED-QUERY-R768.7
#[test]
fn nothing_of_an_erased_row_stays_in_the_tables() {
    let mut graph = Graph::default();
    let secret = json!({ "type": "Zebra", "word": "quagga", "_owner_id": "okapi" });
    graph.write([
        Step::Node("a", json!({ "type": "Agent" })),
        Step::Node("bongo", secret),
    ]);
    let to = json!({ "type": "GNAWS", "note": "kudu" });
    graph.write([Step::Edge("bongo", "a", 0, to)]);
    let words = ["quagga", "okapi", "bongo", "Zebra", "GNAWS", "kudu"];
    assert!(words.iter().all(|word| graph.holds_bytes(word)));

    // A replaced value may wait for the fold of its part, a removed property does not.
    graph.write([Step::Node(
        "bongo",
        json!({ "type": "Zebra", "_owner_id": "okapi" }),
    )]);
    assert!(!graph.holds_bytes("quagga") && !graph.holds_bytes("word"));
    graph.write([Step::NoNode("bongo")]);
    assert!(!graph.holds_bytes("okapi") && !graph.holds_bytes("Zebra"));
    assert!(graph.holds_bytes("bongo"), "the edge still names its end");
    graph.write([Step::NoEdge("bongo", "a", 0)]);
    for word in words {
        assert!(!graph.holds_bytes(word), "{word} stays");
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R768.7
#[test]
fn an_ended_share_leaves_no_entry_under_the_old_label() {
    let mut graph = Graph::default();
    let shared = |with: Value| json!({ "type": "Note", "_grants": with });
    graph.write([Step::Node("a", shared(json!(["impala"])))]);
    graph.write([Step::Edge(
        "a",
        "a",
        0,
        json!({ "type": "IS", "_grants": ["impala"] }),
    )]);
    graph.write([Step::Node("a", shared(json!(["other"])))]);
    graph.write([Step::Edge(
        "a",
        "a",
        0,
        json!({ "type": "IS", "_grants": ["other"] }),
    )]);
    assert!(!graph.holds_bytes("impala"));
    let counts = graph
        .told()
        .into_iter()
        .filter(|entry| entry.starts_with("count n"));
    assert_eq!(counts.count(), 1, "only the new label is counted");
}

// spec: MEDULLA-FEDERATED-QUERY-R768.7
#[test]
fn a_write_meets_a_bounded_number_of_pieces() {
    let mut graph = Graph::default();
    for n in 0..400 {
        graph.write([Step::Node(
            &format!("n{n}"),
            json!({ "type": "Row", "at": n }),
        )]);
        let mut parts = BTreeMap::<u64, usize>::new();
        for (part, _) in graph.mem.pieces.keys() {
            *parts.entry(*part).or_default() += 1;
        }
        assert!(parts.values().all(|pieces| *pieces <= 32), "{parts:?}");
    }
    graph.fold();
    assert!(graph.mem.pieces.is_empty());
}

// spec: MEDULLA-FEDERATED-QUERY-R768.7
#[test]
fn a_damaged_block_is_refused_and_never_read_as_absent() {
    let mut graph = Graph::default();
    graph.write((0..300).map(|_| Step::NoNode("none")));
    let ids: Vec<String> = (0..300).map(|n| format!("n{n}")).collect();
    graph.write(
        ids.iter()
            .map(|id| Step::Node(id, json!({ "type": "Row" }))),
    );
    graph.fold();
    let lost = *graph.mem.blocks.keys().last().unwrap();
    graph.mem.blocks.remove(&lost);
    let read = |graph: &Graph| {
        graph.with(|tree| ids.iter().any(|id| rows::node(tree, id).is_err()))
            || graph.with(|tree| {
                tree.each(&[keys::VALUE], &[], &mut |_, _| Ok(true))
                    .is_err()
            })
            || graph.with(|tree| tree.each(&[keys::NAME], &[], &mut |_, _| Ok(true)).is_err())
            || graph.with(|tree| {
                tree.each(&[keys::CONTENTS], &[], &mut |_, _| Ok(true))
                    .is_err()
            })
    };
    assert!(read(&graph));
}

/// The blocks that the removal of a node with one edge reads, beside `others` other edges.
fn reads_of_a_removal(others: usize) -> usize {
    let names: Vec<String> = (0..=others).map(|number| format!("n{number:06}")).collect();
    let mut graph = Graph::default();
    graph.write(
        (0..others).map(|at| Step::Edge(&names[at], &names[at + 1], 0, json!({"type": "next"}))),
    );
    graph.write([Step::Edge(&names[0], "one", 0, json!({"type": "ends"}))]);
    graph.fold();
    graph.mem.reads.set(0);
    graph.write([Step::NoNode("one")]);
    graph.mem.reads.get()
}

// spec: MEDULLA-DURABLE-KERNEL-R070.8
#[test]
fn a_node_removal_reads_the_edges_of_that_node_only() {
    let (few, many) = (reads_of_a_removal(500), reads_of_a_removal(20_000));
    assert!(
        many <= few * 3,
        "{few} blocks beside 500 edges, {many} beside 20,000"
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R768.7
#[test]
fn labels_made_of_other_keys_are_refused() {
    let mut graph = Graph::default();
    graph.write([Step::Node("a", json!({"type": "Doc"}))]);
    let mut stored = graph.with(|tree| tree.get(&[keys::NEXT])).unwrap().unwrap();
    *stored.last_mut().unwrap() ^= 1;
    let changes = Changes::from([(vec![keys::NEXT], Some(stored))]);
    graph.tree_mut(&no_key(), &Mutex::default(), |tree| {
        tree.write(changes, false)
    });

    let (cipher, opened, mut written) = (no_key(), Mutex::default(), Written::default());
    let refused = Writing {
        stored: Tree {
            pages: &graph.mem,
            cipher: &cipher,
            opened: &opened,
        },
        written: &mut written,
        version: 2,
    }
    .put_node("b", &packed(&json!({"type": "Doc"})), true)
    .unwrap_err();
    assert!(String::from(refused).starts_with("STORED_ROW_UNREADABLE:"));
}

/// A write that puts both ends of an edge does not ask the rows for them, and gives the ordinals
/// that the rows would.
// spec: MEDULLA-DURABLE-KERNEL-R064.13
#[test]
fn a_write_remembers_the_nodes_it_put() {
    let doc = || json!({"type": "Doc"});
    let link = |n: u32| json!({"relationship": "LINKS", "n": n});
    let mut graph = Graph::default();
    graph.write([
        Step::Node("old", doc()),
        Step::Edge("old", "end", 0, link(0)),
    ]);
    graph.write([
        Step::Node("a", doc()),
        Step::Node("b", doc()),
        Step::Edge("a", "b", 0, link(0)),
        Step::Edge("a", "b", 1, link(1)),
        Step::Edge("b", "a", 0, link(0)),
        Step::Edge("a", "b", 2, link(2)),
        // An edge in the place of another one, and one that ends.
        Step::Edge("b", "a", 0, link(3)),
        Step::NoEdge("a", "b", 1),
        Step::Edge("a", "b", 3, link(3)),
        Step::Node("end", doc()),
        Step::Edge("end", "a", 0, link(0)),
        Step::Edge("old", "end", 1, link(1)),
        Step::NoNode("a"),
        Step::Node("a", doc()),
        Step::Edge("a", "b", 4, link(4)),
    ]);
    let mut other = Graph::default();
    other.write([
        Step::Node("old", doc()),
        Step::Edge("old", "end", 0, link(0)),
    ]);
    other.write([
        Step::Edge("end", "a", 0, link(0)),
        Step::Edge("b", "a", 0, link(3)),
        Step::Edge("a", "b", 4, link(4)),
        Step::Edge("a", "b", 3, link(3)),
        Step::Edge("a", "b", 2, link(2)),
        Step::Edge("a", "b", 0, link(0)),
        Step::Edge("old", "end", 1, link(1)),
        Step::Node("a", doc()),
        Step::Node("b", doc()),
        Step::Node("end", doc()),
    ]);
    assert_eq!(graph.told(), other.told());
}

/// Looking for a key in a pack finds what reading the whole pack finds.
// spec: MEDULLA-FEDERATED-QUERY-R768.7
#[test]
fn a_key_is_found_where_reading_all_entries_finds_it() {
    let mut keys = BTreeSet::from([Vec::new()]);
    for number in 0u32..400 {
        let digest = number.wrapping_mul(2_654_435_761).to_be_bytes();
        let letters = digest.map(|byte| b'a' + byte % 3);
        keys.insert(letters[..1 + (number % 4) as usize].to_vec());
        keys.insert([&letters[..], &b"tail".repeat((number % 50) as usize)[..]].concat());
    }
    let keys: Vec<Vec<u8>> = keys.into_iter().collect();
    // Every second key is in the pack, so the others are looked for between them.
    for start in 0..2 {
        let entries: Vec<_> = keys.iter().skip(start).step_by(2).collect();
        let mut pack = pack::Pack::default();
        for key in &entries {
            pack.add(key, key);
        }
        let bytes = pack.into_bytes();
        for wanted in &keys {
            let at = entries.partition_point(|key| *key <= wanted);
            let sought = pack::seek(&bytes, wanted).unwrap();
            let last = at
                .checked_sub(1)
                .map(|at| (&entries[at][..], entries[at] == wanted));
            assert_eq!(sought.found, last, "{wanted:?}");
            assert_eq!(sought.next.as_ref(), entries.get(at).copied(), "{wanted:?}");
        }
    }
    assert!(pack::seek(&[], b"a").unwrap().found.is_none());
    assert!(pack::seek(&[3, 1, b'a', 0], b"a").is_err());
}
