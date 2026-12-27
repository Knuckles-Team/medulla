//! Every right the engine asks a caller for is a registered scope.
//!
//! The capability ledger names one action per method. Many handlers ask for more: an operation
//! picks its right by its kind, a boundary asks for a controller's right, a store for its own.
//! A right the registry does not hold is held by nobody: no identity store grants it and no
//! aggregate scope covers it. This reads the sources, so a new way to ask is found with them.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use medulla_capabilities::scopes::{covered_by, scope_entry, Coverage};
use regex::Regex;

/// The production sources of the workspace, without tests, benches, examples and fixtures.
fn sources() -> Vec<(PathBuf, String)> {
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
        for entry in std::fs::read_dir(dir).expect("a source folder") {
            let path = entry.expect("an entry").path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let aside = name.contains("test") || name.contains("fixtures");
            if aside || matches!(name.as_str(), "benches" | "examples" | "target") {
                continue;
            }
            if path.is_dir() {
                walk(&path, out);
            } else if name.ends_with(".rs") {
                let text = std::fs::read_to_string(&path).expect("a source file");
                out.push((path, production(&text)));
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates");
    let mut out = Vec::new();
    walk(crates, &mut out);
    out
}

/// The text before the module of unit tests, without its comments.
fn production(text: &str) -> String {
    let tests = Regex::new(r"(?m)^#\[cfg\((?:all\()?test\b[^\n]*\]\n(?:#\[[^\n]*\n)*(?:pub(?:\([a-z]+\))? )?mod \w+ \{")
        .expect("a pattern");
    let end = tests.find(text).map_or(text.len(), |found| found.start());
    text[..end]
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .fold(String::new(), |whole, line| whole + line + "\n")
}

/// Every right the sources ask for, with one place that asks.
fn asked() -> BTreeMap<String, PathBuf> {
    let sources = sources();
    let constant =
        Regex::new(r#"const ([A-Z][A-Z0-9_]*): &(?:'static )?str =\s*"([^"]+)""#).unwrap();
    let mut constants: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (_, text) in &sources {
        for found in constant.captures_iter(text) {
            constants
                .entry(found[1].to_string())
                .or_default()
                .insert(found[2].to_string());
        }
    }
    let ways = [
        r#"\b(?:allows_action|allows_method|require_scope|holds_scope)\(\s*(?:&?\w+,\s*)?(?:"([^"]+)"|(?:\w+::)*([A-Z][A-Z0-9_]+)\b)"#,
        r#"\|(?:scope|held|granted)\| \*?(?:scope|held|granted) == (?:"([^"]+)"|(?:\w+::)*([A-Z][A-Z0-9_]+)\b)"#,
    ]
    .map(|way| Regex::new(way).unwrap());
    let chooses = Regex::new(
        r"(?m)^( *)(?:pub(?:\([a-z]+\))? )?(?:const )?fn \w*(?:action|scope)\w*\([^)]*\) -> (?:Option<)?&'static str>? \{",
    )
    .unwrap();
    let named = Regex::new(r#""([a-z][a-z0-9_-]*(?::[a-z][a-z0-9_-]*)+)"|\b((?:\w+_)?SCOPE(?:_\w+)?|[A-Z_]+_ACTION)\b"#).unwrap();

    let mut asked = BTreeMap::new();
    let mut ask = |found: &regex::Captures<'_>, path: &Path| {
        let rights: Vec<String> = match (found.get(1), found.get(2)) {
            (Some(right), _) => vec![right.as_str().to_string()],
            (None, Some(name)) => constants
                .get(name.as_str())
                .into_iter()
                .flatten()
                .cloned()
                .collect(),
            (None, None) => Vec::new(),
        };
        for right in rights.into_iter().filter(|right| right.contains(':')) {
            asked.entry(right).or_insert_with(|| path.to_path_buf());
        }
    };
    for (path, text) in &sources {
        for way in &ways {
            for found in way.captures_iter(text) {
                ask(&found, path);
            }
        }
        for head in chooses.captures_iter(text) {
            let start = head.get(0).unwrap().end();
            let close = format!("\n{}}}", &head[1]);
            let end = text[start..]
                .find(&close)
                .map_or(text.len(), |at| start + at);
            for found in named.captures_iter(&text[start..end]) {
                ask(&found, path);
            }
        }
    }
    asked
}

// spec: MEDULLA-IDENTITY-R004
// spec: MEDULLA-IDENTITY-R760.36
#[test]
fn every_right_the_sources_ask_for_is_registered() {
    let asked = asked();
    // One of each way to ask, so a pattern that finds nothing is not taken for a clean tree.
    for known in [
        "graph:admin",
        "work:submit",
        "admin:decision-catalog",
        "admin:decision-head",
        "admin:decision-policy",
        "resource:read:aggregate",
        "source:reconcile-empty",
        "catalog:usage:principals",
        "skills:author",
        "source:transcript:read",
    ] {
        assert!(asked.contains_key(known), "{known} is not found any more");
    }
    let missing: Vec<_> = asked
        .iter()
        .filter(|(right, _)| scope_entry(right).is_none())
        .collect();
    assert!(missing.is_empty(), "nobody can hold: {missing:#?}");
}

// spec: MEDULLA-IDENTITY-R760.36
#[test]
fn an_administrator_scope_covers_the_publication_of_every_kind_of_component() {
    let source = include_str!("../../medulla-agent-types/src/agent_component.rs");
    let head = source
        .find("pub fn publish_authz_action(self)")
        .expect("the choice by kind");
    let body = &source[head..head + source[head..].find("\n    }\n").expect("its end")];
    let right = Regex::new(r#"=> "([^"]+)""#).unwrap();
    let rights: BTreeSet<&str> = right
        .captures_iter(body)
        .map(|found| found.get(1).unwrap().as_str())
        .collect();
    assert!(rights.len() > 3, "{rights:?}");
    for right in rights {
        assert_ne!(covered_by(right), Coverage::Nothing, "{right}");
        if right.starts_with("admin:") {
            assert_eq!(covered_by(right), Coverage::Admin, "{right}");
        }
    }
}
