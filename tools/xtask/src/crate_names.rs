//! `cargo xtask crate-names`: a crate name states its domain, and one table names its layer.
//!
//! A name is `medulla-<domain>` or `medulla-<domain>-<role>`, without a token that says nothing,
//! without a version and with the role `tests` only for the crates of the `tests` layer. A
//! description says what the crate is for, not where it was cut from. The first line of each
//! `lib.rs` names the layer that `cargo_layers` in `pyproject.toml` gives the crate. The check
//! lists every violation; there is no allow-list, no baseline and no override.

use crate::workspace_members::{self, Member};
use std::collections::BTreeMap;
use std::path::Path;
use toml_edit::DocumentMut;

pub const NAME: &str = "crate-names";
pub const SUMMARY: &str =
    "every crate name states its domain, and its lib.rs names the layer of pyproject.toml";

/// Tokens that say nothing about what a crate holds.
const VAGUE_TOKENS: [&str; 13] = [
    "util", "common", "misc", "base", "helper", "shared", "support", "internal", "impl", "new",
    "old", "extra", "h",
];

/// The name the workspace had before, as a description used to start.
const RETIRED_PREFIX: &str = "medulla-engine:";

/// Phrases that say where a crate was cut from.
const CUT_PHRASES: [&str; 8] = [
    "partition of",
    "split from",
    "split out",
    "split into",
    "(split:",
    "crate-split",
    "core split",
    "test partition",
];

const TESTS_LAYER: &str = "tests";

fn is_version(token: &str) -> bool {
    let digits = token.strip_prefix('v').unwrap_or_default();
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// The layer of every crate, by the coupling policy in `pyproject.toml`.
fn layers(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let path = root.join("pyproject.toml");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("CANNOT RUN: {}: {e}", path.display()))?;
    let policy: DocumentMut = text
        .parse()
        .map_err(|e| format!("CANNOT RUN: {}: {e}", path.display()))?;
    let entries = policy["tool"]["pipelines_hooks"]["coupling"]["cargo_layers"]
        .as_array_of_tables()
        .ok_or("CANNOT RUN: pyproject.toml has no cargo_layers")?;
    let mut found = BTreeMap::new();
    for entry in entries {
        let layer = entry["name"].as_str().unwrap_or_default();
        for unit in entry["units"].as_array().into_iter().flatten() {
            if let Some(unit) = unit.as_str() {
                found.insert(unit.to_owned(), layer.to_owned());
            }
        }
    }
    Ok(found)
}

/// The layer the first line of the crate's `lib.rs` names, or that line as it is.
fn header_layer(member: &Member) -> Result<Option<String>, String> {
    // The layer line stands in the library, else in the program of a crate that has none.
    let lib = ["src/lib.rs", "src/main.rs"].map(|file| member.dir.join(file));
    let Some(text) = lib
        .iter()
        .find_map(|file| std::fs::read_to_string(file).ok())
    else {
        return Err(format!("CANNOT RUN: {} has no source", member.name));
    };
    let first = text.lines().next().unwrap_or_default();
    let named = first
        .strip_prefix("//! Layer: ")
        .and_then(|rest| rest.split_once('.'));
    Ok(named.map(|(layer, _)| layer.to_owned()))
}

fn findings(member: &Member, layer: Option<&str>, header: Option<&str>) -> Vec<String> {
    let name = &member.name;
    let mut found = Vec::new();
    let tokens: Vec<&str> = name.split('-').collect();
    if tokens.first() != Some(&"medulla") || tokens.len() < 2 {
        found.push(format!(
            "CRATE_NAME_VAGUE: {name}: a name is medulla-<domain>"
        ));
    }
    for token in &tokens[1..] {
        if VAGUE_TOKENS.contains(token) {
            found.push(format!(
                "CRATE_NAME_VAGUE: {name}: `{token}` says nothing about what the crate holds"
            ));
        } else if is_version(token) {
            found.push(format!("CRATE_NAME_VAGUE: {name}: `{token}` is a version"));
        }
    }
    if tokens.last() == Some(&"tests") && layer != Some(TESTS_LAYER) {
        found.push(format!(
            "CRATE_NAME_VAGUE: {name}: only a crate of the layer `{TESTS_LAYER}` ends in `tests`"
        ));
    }
    let description = member.description.to_lowercase();
    if description.starts_with(RETIRED_PREFIX) {
        found.push(format!(
            "CRATE_NAME_RETIRED: {name}: the description starts with `{RETIRED_PREFIX}`"
        ));
    }
    for phrase in CUT_PHRASES {
        if description.contains(phrase) {
            found.push(format!(
                "CRATE_DESCRIPTION_CUT: {name}: say what the crate is for, not `{phrase}`"
            ));
        }
    }
    if header != layer {
        found.push(format!(
            "CRATE_LAYER_HEADER_MISMATCH: {name}: the first line of its source names {}, \
             pyproject.toml {}",
            header.map_or("no layer".to_owned(), |layer| format!("`{layer}`")),
            layer.map_or("none".to_owned(), |layer| format!("`{layer}`")),
        ));
    }
    found
}

fn check(members: &[Member], layers: &BTreeMap<String, String>) -> Result<usize, String> {
    let mut found = Vec::new();
    for member in members {
        let header = header_layer(member)?;
        let layer = layers.get(&member.name).map(String::as_str);
        found.extend(findings(member, layer, header.as_deref()));
    }
    workspace_members::verdict(members.len(), found)
}

pub fn run(root: &Path, _args: &[String]) -> Result<(), String> {
    let checked = check(&workspace_members::read(root)?, &layers(root)?)?;
    println!("{NAME}: PASS: {checked} crate(s) state their domain and their layer");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tempdir::Tree;

    const POLICY: &str = r#"
[[tool.pipelines_hooks.coupling.cargo_layers]]
name = "storage"
units = ["medulla-store", "medulla-h-admin", "medulla-base", "medulla-types-v2", "medulla-old-name", "medulla-cut", "medulla-lost"]

[[tool.pipelines_hooks.coupling.cargo_layers]]
name = "adapters"
units = ["medulla-widget-tests"]

[[tool.pipelines_hooks.coupling.cargo_layers]]
name = "tests"
units = ["medulla-store-tests"]
"#;

    const STORAGE: &str = "//! Layer: storage.\n";

    fn told(crates: &[(&str, &str, &str)]) -> Result<usize, String> {
        let mut files = vec![("pyproject.toml".to_owned(), POLICY.to_owned())];
        for (name, _, header) in crates {
            files.push((format!("{name}/src/lib.rs"), (*header).to_owned()));
        }
        let files: Vec<(&str, &str)> = files
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let tree = Tree::new(&files);
        let members: Vec<Member> = crates
            .iter()
            .map(|(name, description, _)| Member {
                name: (*name).to_owned(),
                dir: tree.path().join(name),
                description: (*description).to_owned(),
                ..Member::default()
            })
            .collect();
        check(&members, &layers(tree.path())?)
    }

    // spec: MEDULLA-CONTRACT-R085.1
    #[test]
    fn a_crate_named_base_or_h_or_with_a_version_suffix_fails() {
        let good = ("medulla-store", "Keeps rows.", STORAGE);
        let err = told(&[
            good,
            ("medulla-h-admin", "Answers.", STORAGE),
            ("medulla-base", "Holds.", STORAGE),
            ("medulla-types-v2", "Types.", STORAGE),
        ])
        .unwrap_err();
        for name in ["medulla-h-admin", "medulla-base", "medulla-types-v2"] {
            assert!(err.contains(&format!("CRATE_NAME_VAGUE: {name}:")), "{err}");
        }
        assert!(!err.contains("medulla-store:"), "{err}");
        assert_eq!(told(&[good]), Ok(1));
        assert!(told(&[]).unwrap_err().starts_with("CANNOT RUN"));
    }

    // spec: MEDULLA-CONTRACT-R085.1
    #[test]
    fn a_lib_header_that_names_another_layer_than_pyproject_fails() {
        for header in [
            "//! Layer: engine.\n",
            "//! Layer L5\n",
            "//! Keeps rows.\n",
            "",
        ] {
            let err = told(&[("medulla-lost", "Keeps rows.", header)]).unwrap_err();
            assert!(
                err.contains("CRATE_LAYER_HEADER_MISMATCH: medulla-lost"),
                "{err}"
            );
        }
    }

    // spec: MEDULLA-CONTRACT-R085.1
    // spec: MEDULLA-CONTRACT-R085.4
    #[test]
    fn a_retired_prefix_or_a_cut_phrase_in_a_description_fails() {
        let err = told(&[
            ("medulla-old-name", "Medulla-Engine: rows", STORAGE),
            ("medulla-cut", "The rows, split from medulla-core", STORAGE),
        ])
        .unwrap_err();
        assert!(
            err.contains("CRATE_NAME_RETIRED: medulla-old-name"),
            "{err}"
        );
        assert!(err.contains("CRATE_DESCRIPTION_CUT: medulla-cut"), "{err}");
    }

    // spec: MEDULLA-CONTRACT-R085.1
    #[test]
    fn a_tests_role_outside_the_tests_layer_fails() {
        let err =
            told(&[("medulla-widget-tests", "Tests.", "//! Layer: adapters.\n")]).unwrap_err();
        assert!(
            err.contains("CRATE_NAME_VAGUE: medulla-widget-tests"),
            "{err}"
        );
        assert_eq!(
            told(&[("medulla-store-tests", "Tests.", "//! Layer: tests.\n")]),
            Ok(1)
        );
    }

    // spec: MEDULLA-CONTRACT-R085.1
    // spec: MEDULLA-CONTRACT-R085.3
    // spec: MEDULLA-CONTRACT-R085.4
    #[test]
    fn crate_names_hold_for_this_repository() {
        let root = &crate::workspace_root();
        let members = workspace_members::read(root).expect("members");
        check(&members, &layers(root).expect("layers")).expect("every crate states its domain");
        let registered = crate::CHECKS.iter().find(|c| c.name == NAME);
        assert!(registered.is_some_and(|check| !check.standalone));
    }
}
