//! The two lists of the door of the graph right (MEDULLA-IDENTITY-R779.3), held against the
//! schema of the protocol.

use std::collections::BTreeSet;

use serde_json::Value;

use super::super::policy_door::names_a_graph;
use super::*;

/// The fields under a key of a graph that name none the door asks about, one a line, with why:
/// `Method path: reason`. A line covers what is below its path.
const NAMES_NO_GRAPH: &str = include_str!("names_no_graph.txt");

/// The last keys of the free texts that name no graph in any method, one a line: an id, a time, a
/// digest, a text for people. A key that can name one, as `resource`, `query`, `scope` or
/// `target`, is not here, so each of its places has a line of its own.
const PLAIN_KEYS: &str = include_str!("plain_keys.txt");

/// Whether `key` names a part or a record of a graph: a branch, a view or a batch.
fn names_a_part(key: &str) -> bool {
    key.split('_')
        .any(|word| matches!(word, "branch" | "branches" | "view" | "views" | "batches"))
}

/// The encoded bodies that hold the values of a row, a query or a pattern and never a name of a
/// graph. An encoded body under another key hides its texts from the schema, so it is listed.
const BODIES_OF_VALUES: [&str; 20] = [
    "action_msgpack",
    "bundle_msgpack",
    "conditions_msgpack",
    "def_msgpack",
    "expected_metadata_msgpack",
    "files_msgpack",
    "left_ts_msgpack",
    "locus_msgpack",
    "obs_msgpack",
    "params_msgpack",
    "pattern_msgpack",
    "points_msgpack",
    "policy_msgpack",
    "pose_msgpack",
    "properties_msgpack",
    "props_msgpack",
    "semantic_props_msgpack",
    "set_metadata_msgpack",
    "updates_msgpack",
    "value_msgpack",
];

fn hides_names(key: &str) -> bool {
    key.ends_with("_msgpack") && !BODIES_OF_VALUES.contains(&key)
}

/// Walks the schema of the parameters of one method.
struct Walk<'s> {
    defs: &'s Value,
    /// The paths of the lines that cover a field of this method.
    covered: Vec<&'s str>,
    keys: Vec<String>,
    /// The definitions the walk is inside of; one that holds itself ends it.
    inside: Vec<String>,
    found: BTreeSet<String>,
    /// The paths of the other free texts, whose key does not say that it names a graph.
    others: BTreeSet<String>,
}

impl Walk<'_> {
    fn path(&self) -> String {
        self.keys.join(".")
    }

    fn covers(&self, path: &str) -> bool {
        self.covered.iter().any(|line| {
            path.strip_prefix(line)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        })
    }

    /// Whether the text or bytes at this place name a graph or a part of one.
    fn names(&self) -> bool {
        self.keys.iter().any(|key| names_a_graph(key))
            || self
                .keys
                .last()
                .is_some_and(|key| names_a_part(key) || hides_names(key))
    }

    fn definition(&mut self, schema: &serde_json::Map<String, Value>) {
        let Some(name) = schema.get("$ref").and_then(Value::as_str) else {
            return;
        };
        let name = name.rsplit('/').next().unwrap().to_string();
        if self.inside.contains(&name) {
            return;
        }
        let definition = &self.defs[&name];
        self.inside.push(name);
        self.walk(definition);
        self.inside.pop();
    }

    fn walk(&mut self, schema: &Value) {
        let Value::Object(schema) = schema else {
            return;
        };
        if self.covers(&self.path()) {
            return;
        }
        self.definition(schema);
        if holds_a_name(schema) {
            let names = self.names();
            let path = self.path();
            if names {
                self.found.insert(path);
            } else {
                self.others.insert(path);
            }
        }
        for group in ["oneOf", "anyOf", "allOf", "prefixItems"] {
            let parts = schema.get(group).and_then(Value::as_array);
            parts.into_iter().flatten().for_each(|part| self.walk(part));
        }
        for one in ["items", "additionalProperties"] {
            schema.get(one).into_iter().for_each(|part| self.walk(part));
        }
        let fields = schema.get("properties").and_then(Value::as_object);
        for (key, field) in fields.into_iter().flatten() {
            self.keys.push(key.clone());
            self.walk(field);
            self.keys.pop();
        }
    }
}

/// Whether a value of `schema` is a free text or bytes. A closed word names nothing.
fn holds_a_name(schema: &serde_json::Map<String, Value>) -> bool {
    let is = |schema: &Value, kind: &str| match schema.get("type") {
        Some(Value::String(own)) => own == kind,
        Some(Value::Array(own)) => own.iter().any(|own| own == kind),
        _ => false,
    };
    let whole = Value::Object(schema.clone());
    let bytes = schema
        .get("items")
        .is_some_and(|items| items.get("format").and_then(Value::as_str) == Some("uint8"));
    let closed = ["enum", "const"]
        .iter()
        .any(|word| schema.contains_key(*word));
    (is(&whole, "string") && !closed) || bytes
}

/// The parameters of each method, by its name.
fn parameters(schema: &Value) -> Vec<(String, Value)> {
    let methods = schema["oneOf"].as_array().expect("one schema a method");
    methods
        .iter()
        .filter_map(|method| {
            let fields = &method["properties"];
            let name = fields["method"]["const"].as_str()?.to_string();
            Some((name, fields["params"].clone()))
        })
        .collect()
}

fn lines_of<'l>(lines: &'l [(&str, &'l str)], method: &str) -> Vec<&'l str> {
    let own = lines.iter().filter(|(name, _)| *name == method);
    own.map(|(_, path)| *path).collect()
}

/// Every free text of a request names a graph with the right it needs, or is said to name none.
/// A new field fails here until one of the two is said, whatever its key is.
// spec: MEDULLA-IDENTITY-R779.3
#[test]
fn every_field_that_names_a_graph_is_asked_about() {
    let schema = serde_json::to_value(schemars::schema_for!(Method)).unwrap();
    let excepted: Vec<(&str, &str)> = NAMES_NO_GRAPH
        .lines()
        .filter_map(|line| line.split_once(": ")?.0.split_once(' '))
        .collect();
    assert_eq!(excepted.len(), NAMES_NO_GRAPH.lines().count());
    let plain: BTreeSet<&str> = PLAIN_KEYS.lines().collect();
    let methods = parameters(&schema);
    assert_eq!(methods.len(), Method::variant_names().len());
    let mut missing = Vec::new();
    let mut unused = Vec::new();
    for (method, parameters) in &methods {
        let mut walk = Walk {
            defs: &schema["$defs"],
            covered: lines_of(&excepted, method),
            keys: Vec::new(),
            inside: Vec::new(),
            found: BTreeSet::new(),
            others: BTreeSet::new(),
        };
        walk.walk(parameters);
        let named: BTreeSet<String> = NAMED
            .get(method.as_str())
            .into_iter()
            .flatten()
            .map(|named| named.path.to_string())
            .collect();
        let is_part = |path: &&String| {
            !path.split('.').any(names_a_graph) && !path.rsplit('.').next().is_some_and(hides_names)
        };
        // A branch or a view belongs to the graph the same request names.
        let of_a_named = |path: &&String| is_part(path) && !named.is_empty();
        let left = walk.found.iter().filter(|path| !named.contains(*path));
        missing.extend(
            left.filter(|path| !of_a_named(path))
                .map(|path| format!("{method} {path}")),
        );
        let is_plain = |path: &&String| {
            let last = path.rsplit('.').next().unwrap_or_default();
            plain.contains(last) || BODIES_OF_VALUES.contains(&last)
        };
        let unsaid = walk.others.iter().filter(|path| !is_plain(path));
        missing.extend(unsaid.map(|path| format!("{method} {path}")));
        let gone = named.iter().filter(|path| !walk.found.contains(*path));
        unused.extend(gone.map(|path| format!("{method} {path}")));
    }
    assert!(
        missing.is_empty() && unused.is_empty(),
        "graph_right/named.txt lists each field that names a graph with the right it needs, and \
         graph_right/names_no_graph.txt or, by the last key, graph_right/plain_keys.txt the ones \
         that name none: missing {missing:#?}, without a \
         field {unused:#?}"
    );
}

// spec: MEDULLA-IDENTITY-R779.3
#[test]
fn each_line_of_the_lists_is_well_formed_and_of_a_method() {
    let known: BTreeSet<&str> = Method::variant_names().iter().copied().collect();
    let named: Vec<&str> = include_str!("named.txt").lines().collect();
    let without_own: Vec<&str> = include_str!("without_own.txt").lines().collect();
    let excepted: Vec<&str> = NAMES_NO_GRAPH.lines().collect();
    for (file, lines) in [
        ("named.txt", &named),
        ("without_own.txt", &without_own),
        ("names_no_graph.txt", &excepted),
        ("plain_keys.txt", &PLAIN_KEYS.lines().collect()),
    ] {
        assert!(lines.is_sorted(), "{file} is sorted");
        if file == "plain_keys.txt" {
            continue;
        }
        for line in lines {
            let method = line.split([' ', ':']).next().unwrap();
            assert!(known.contains(method), "{file}: {method} is no method");
        }
    }
    // An exception says why, and the place in the code that shows it.
    let crates = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    for line in without_own {
        let (_, reason) = line.split_once(": ").expect(line);
        let (why, place) = reason.rsplit_once(" (").expect(line);
        let place = place.strip_suffix(')').expect(line);
        let there = std::path::Path::new(crates).join(place).is_file();
        assert!(!why.is_empty() && there, "without_own.txt: {line}");
    }
    for line in named {
        let words: Vec<&str> = line.split(' ').collect();
        let form = words.len() == 3 || (words.len() == 4 && ["own", "view"].contains(&words[3]));
        let right = words.get(2).copied().unwrap_or_default();
        assert!(
            form && ["read", "write", "method"].contains(&right),
            "named.txt: {line}"
        );
    }
}

/// The door asks about each line whatever else the request holds, so no argument is judged first.
// spec: MEDULLA-IDENTITY-R779.3
#[test]
fn each_line_asks_for_its_graph_and_its_right() {
    for (method, lines) in NAMED.iter() {
        for line in lines {
            let texts = [(line.path.to_string(), "theirs".to_string())];
            for of_method in [AccessLevel::Read, AccessLevel::Write] {
                let asked = asked_by_name(lines, &texts, "own", of_method);
                let right = line.right.unwrap_or(of_method);
                assert!(
                    asked.contains(&("theirs".to_string(), right)),
                    "{method} {}",
                    line.path
                );
            }
        }
        let left_out = asked_by_name(lines, &[], "own", AccessLevel::Read);
        let or_own = lines.iter().filter(|line| line.or_own).count();
        assert_eq!(left_out.len(), or_own, "{method}");
    }
}

// spec: MEDULLA-IDENTITY-R779.3
#[test]
fn a_method_asks_for_the_graph_it_is_addressed_to_and_the_ones_it_names() {
    let own = |method: &Method| asked(method, "own");
    let write = ("own".to_string(), AccessLevel::Write);
    let read = ("own".to_string(), AccessLevel::Read);
    assert_eq!(own(&Method::Ping), []);
    assert_eq!(own(&Method::GetNodes), [read]);
    let begin = |graph: Option<&str>| Method::BeginTxn {
        graph: graph.map(str::to_string),
        isolation: None,
    };
    assert_eq!(own(&begin(None)), [write]);
    let other = ("other".to_string(), AccessLevel::Write);
    assert_eq!(own(&begin(Some("other"))), [other]);
    let batches = vec![
        ("one", serde_bytes::ByteBuf::from(vec![0x90])),
        ("two", serde_bytes::ByteBuf::from(vec![0x90])),
    ];
    let batches = Method::MultiGraphBatchUpdate {
        batches_msgpack: rmp_serde::to_vec_named(&batches).unwrap(),
    };
    let both = ["one", "two"].map(|graph| (graph.to_string(), AccessLevel::Write));
    assert_eq!(own(&batches), both);
}

/// A form of a method that does use the graph asks for it, although its method is an exception.
// spec: MEDULLA-IDENTITY-R779.3
#[test]
fn a_form_that_uses_the_graph_asks_for_it() {
    let shared = |shared| Method::KvPut {
        namespace: "settings".into(),
        key: "colour".into(),
        value: vec![1],
        shared,
    };
    let read = |graph: &str| vec![(graph.to_string(), AccessLevel::Read)];
    assert_eq!(asked(&shared(true), "own"), read("own"));
    assert_eq!(asked(&shared(false), "own"), []);
    let decide = Method::AccessRequestDecide {
        tenant: "t".into(),
        product: "p".into(),
        principal: "a".into(),
        approve: true,
    };
    assert_eq!(asked(&decide, "own"), read("own"));
    let awaited = |resource: &str| Method::AwaitWatermark {
        resource: resource.into(),
        at_least: 1,
        deadline_ms: 1,
    };
    assert_eq!(asked(&awaited("graph:theirs"), "own"), read("theirs"));
    let projection = asked(&awaited("projection:worker@theirs"), "own");
    assert_eq!(projection, read("theirs"));
    assert_eq!(asked(&awaited("catalog:files"), "own"), []);
}

/// Where the decision crates look at a graph or its ledger, and how often.
const LOOKS: [&str; 7] = [
    "commit_capacity_lease_published",
    "ensure_graph_resident",
    "open_graphs",
    "open_pack_graphs",
    "read_capacity_headroom",
    "registry.get",
    "registry.loaded",
];

/// The sources of the decision crates without their tests, by path from the crates.
fn decision_sources(folder: &std::path::Path, found: &mut Vec<(String, String)>) {
    let crates = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.strip_prefix(crates).unwrap().display().to_string();
        if name.contains("test") {
            continue;
        }
        if path.is_dir() {
            decision_sources(&path, found);
        } else if name.ends_with(".rs") {
            found.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
}

/// The code of a source file without spaces, comments and the tests at its end.
fn code_of(source: &str) -> String {
    let source = source.split("#[cfg(test)]\nmod tests").next().unwrap();
    let lines = source.lines().map(|line| line.split("//").next().unwrap());
    lines.flat_map(str::split_whitespace).collect()
}

/// A question or a write of the decision log takes a graph from free text, so the field lists do
/// not hold it. Every place of the decision crates that looks at a graph is listed with what asks
/// the right, and a new place fails here.
// spec: MEDULLA-IDENTITY-R779.3
#[test]
fn every_place_that_reads_a_graph_for_a_decision_is_known() {
    let crates = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
    let mut sources = Vec::new();
    for entry in std::fs::read_dir(crates).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with("medulla-h-decide") && !name.contains("test") {
            decision_sources(&path.join("src"), &mut sources);
        }
    }
    let mut found = BTreeSet::new();
    for (name, source) in &sources {
        let code = code_of(source);
        for look in LOOKS {
            match code.matches(&format!("{look}(")).count() {
                0 => {}
                times => drop(found.insert(format!("{name} {look} {times}"))),
            }
        }
    }
    let listed: BTreeSet<String> = include_str!("decision_readers.txt")
        .lines()
        .map(|line| line.split_once(": ").expect(line).0.to_string())
        .collect();
    assert_eq!(found, listed, "graph_right/decision_readers.txt");
}
