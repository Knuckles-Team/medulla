//! MEDULLA-CONTRACT-R075.2: one digest per package for the closure of its inputs.
//!
//! `cargo xtask crate-digest --package <name> [--features <list>] [--metadata <file>]` and `--all`
//! print `<package> <sha256 hex>` per line. The digest covers the tracked files (git blob id and
//! path) of the package and of every workspace package it depends on (normal, build and dev), the
//! root `[workspace.dependencies]` and `[profile.*]` tables, the `Cargo.lock` lines of the
//! non-workspace packages of the closure, their resolved features and the `--features` argument.
//! A change in a leaf crate changes the digest of every reverse dependency and of no other package.

use crate::ci_affected_crates::{owner, packages, reverse_edges};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use toml_edit::{DocumentMut, Item};

pub const NAME: &str = "crate-digest";
pub const SUMMARY: &str = "one digest per package for the closure of its inputs";

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
    };
    let metadata = match value("--metadata") {
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?,
        None => command(
            root,
            "cargo",
            &["metadata", "--format-version", "1", "--locked"],
        )?,
    };
    let metadata: Value = serde_json::from_str(&metadata).map_err(|e| format!("metadata: {e}"))?;
    let files = command(root, "git", &["ls-files", "-s"])?;
    let read =
        |name: &str| std::fs::read_to_string(root.join(name)).map_err(|e| format!("{name}: {e}"));
    let (lock, manifest) = (read("Cargo.lock")?, read("Cargo.toml")?);
    let features = value("--features").map_or("", String::as_str);
    let names: Vec<String> =
        match value("--package") {
            Some(name) => vec![name.clone()],
            None if args.iter().any(|a| a == "--all") => packages(&metadata).into_keys().collect(),
            None => return Err(
                "usage: cargo xtask crate-digest (--package <name> | --all) [--features <list>]"
                    .into(),
            ),
        };
    for name in names {
        match digest(&metadata, &lock, &manifest, &files, &name, features) {
            Ok(sum) => println!("{name} {sum}"),
            Err(message) => {
                eprintln!("{message}");
                std::process::exit(2);
            }
        }
    }
    Ok(())
}

fn command(root: &Path, program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{program} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The workspace packages `name` depends on, itself included (every dependency kind).
fn closure(metadata: &Value, name: &str) -> BTreeSet<String> {
    let all = packages(metadata);
    let names: BTreeSet<&String> = all.keys().collect();
    let mut forward: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (dep, users) in reverse_edges(metadata, &names) {
        for user in users {
            forward.entry(user).or_default().insert(dep.clone());
        }
    }
    let mut seen = BTreeSet::from([name.to_string()]);
    let mut todo = vec![name.to_string()];
    while let Some(next) = todo.pop() {
        for dep in forward.get(&next).into_iter().flatten() {
            if seen.insert(dep.clone()) {
                todo.push(dep.clone());
            }
        }
    }
    seen
}

/// The resolved features of every package id reachable from the workspace package `name`.
fn resolved(metadata: &Value, name: &str) -> BTreeMap<String, Vec<String>> {
    let nodes: BTreeMap<&str, &Value> = metadata["resolve"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| Some((n["id"].as_str()?, n)))
        .collect();
    let id_of = |n: &str| {
        metadata["packages"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["name"] == n)
            .and_then(|p| p["id"].as_str())
    };
    let mut out = BTreeMap::new();
    let mut todo: Vec<String> = id_of(name).map(String::from).into_iter().collect();
    while let Some(id) = todo.pop() {
        let Some(node) = nodes.get(id.as_str()) else {
            continue;
        };
        let mut features: Vec<String> = node["features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f.as_str().map(String::from))
            .collect();
        features.sort();
        if out.insert(id.clone(), features).is_none() {
            todo.extend(
                node["deps"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|d| d["pkg"].as_str().map(String::from)),
            );
        }
    }
    out
}

/// A value as text without its comments or spacing, so only the content changes a digest.
fn value_text(value: &toml_edit::Value) -> String {
    use toml_edit::Value as V;
    match value {
        V::String(s) => format!("{:?}", s.value()),
        V::Integer(i) => i.value().to_string(),
        V::Float(f) => f.value().to_string(),
        V::Boolean(b) => b.value().to_string(),
        V::Datetime(d) => format!("{:?}", d.value()),
        V::Array(a) => format!(
            "[{}]",
            a.iter().map(value_text).collect::<Vec<_>>().join(",")
        ),
        V::InlineTable(t) => {
            let mut entries: Vec<String> = t
                .iter()
                .map(|(k, v)| format!("{k}={}", value_text(v)))
                .collect();
            entries.sort();
            format!("{{{}}}", entries.join(","))
        }
    }
}

fn canonical(item: &Item, path: &str, out: &mut Vec<String>) {
    match item {
        Item::Table(t) => t
            .iter()
            .for_each(|(k, v)| canonical(v, &format!("{path}.{k}"), out)),
        Item::Value(v) => out.push(format!("{path}={}", value_text(v))),
        _ => {}
    }
}

/// The digest of `package` and its closure; pure over the metadata, lock, manifest and file list.
pub fn digest(
    metadata: &Value,
    lock: &str,
    manifest: &str,
    ls_files: &str,
    package: &str,
    features: &str,
) -> Result<String, String> {
    let all = packages(metadata);
    if !all.contains_key(package) {
        return Err(format!("CRATE_DIGEST_UNKNOWN_PACKAGE: {package}"));
    }
    let members = closure(metadata, package);
    let mut lines: Vec<String> = Vec::new();
    for entry in ls_files.lines() {
        let Some((meta, path)) = entry.split_once('\t') else {
            continue;
        };
        if owner(path, &all).is_some_and(|o| members.contains(&o)) {
            lines.push(format!(
                "file {path} {}",
                meta.split(' ').nth(1).unwrap_or("")
            ));
        }
    }
    let doc: DocumentMut = manifest.parse().map_err(|e| format!("Cargo.toml: {e}"))?;
    for table in ["workspace.dependencies", "profile"] {
        let mut item = Some(doc.as_item());
        for key in table.split('.') {
            item = item.and_then(|i| i.get(key));
        }
        if let Some(item) = item {
            canonical(item, table, &mut lines);
        }
    }
    let graph = resolved(metadata, package);
    let external: BTreeSet<(String, String)> = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| graph.contains_key(p["id"].as_str().unwrap_or("")) && p["source"].is_string())
        .map(|p| {
            (
                p["name"].as_str().unwrap_or("").into(),
                p["version"].as_str().unwrap_or("").into(),
            )
        })
        .collect();
    let lockdoc: DocumentMut = lock.parse().map_err(|e| format!("Cargo.lock: {e}"))?;
    for pkg in lockdoc["package"]
        .as_array_of_tables()
        .into_iter()
        .flatten()
    {
        let field = |k: &str| pkg.get(k).and_then(Item::as_str).unwrap_or("");
        if external.contains(&(field("name").into(), field("version").into())) {
            lines.push(format!(
                "lock {} {} {} {}",
                field("name"),
                field("version"),
                field("source"),
                field("checksum")
            ));
        }
    }
    for pkg in metadata["packages"].as_array().into_iter().flatten() {
        if let Some(feats) = graph.get(pkg["id"].as_str().unwrap_or("")) {
            lines.push(format!(
                "features {} {} {}",
                pkg["name"].as_str().unwrap_or(""),
                pkg["version"].as_str().unwrap_or(""),
                feats.join(",")
            ));
        }
    }
    lines.push(format!("arg features {features}"));
    lines.sort();
    let mut hasher = Sha256::new();
    lines.iter().for_each(|l| hasher.update(format!("{l}\n")));
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MANIFEST: &str =
        "[workspace.dependencies]\nserde = \"1\"\n[profile.dev]\ncodegen-units = 256\n";
    const LOCK: &str = "[[package]]\nname = \"serde\"\nversion = \"1.0.0\"\nsource = \"registry+x\"\nchecksum = \"abc\"\n";
    const FILES: &str = "100644 aaa 0\tcrates/leaf/src/lib.rs\n100644 bbb 0\tcrates/user/src/lib.rs\n100644 ccc 0\tcrates/other/src/lib.rs\n";

    fn meta(root: &str) -> Value {
        let pkg = |name: &str, deps: &[&str]| {
            let mut dependencies: Vec<Value> = deps
                .iter()
                .map(|d| json!({"name": d, "path": "/x"}))
                .collect();
            dependencies.push(json!({"name": "serde"}));
            json!({"id": name, "name": name, "version": "0.1.0", "source": null, "manifest_path": format!("{root}/crates/{name}/Cargo.toml"), "dependencies": dependencies})
        };
        let serde = json!({"id": "serde", "name": "serde", "version": "1.0.0", "source": "registry+x", "manifest_path": "/r/serde/Cargo.toml", "dependencies": []});
        let node = |id: &str, deps: &[&str]| json!({"id": id, "features": ["std"], "deps": deps.iter().map(|d| json!({"pkg": d})).collect::<Vec<_>>()});
        json!({"workspace_root": root, "packages": [pkg("leaf", &[]), pkg("user", &["leaf"]), pkg("other", &[]), serde],
               "workspace_members": ["leaf", "user", "other"],
               "resolve": {"nodes": [node("leaf", &["serde"]), node("user", &["leaf"]), node("other", &[]), node("serde", &[])]}})
    }

    fn all(root: &str, files: &str) -> Vec<String> {
        ["leaf", "user", "other"]
            .iter()
            .map(|p| digest(&meta(root), LOCK, MANIFEST, files, p, "").unwrap())
            .collect()
    }

    #[test]
    fn a_leaf_change_changes_its_reverse_dependencies_and_no_other_package() {
        // spec: MEDULLA-CONTRACT-R075.2
        let before = all("/ws", FILES);
        let after = all("/ws", &FILES.replace("aaa", "zzz"));
        assert_ne!(before[0], after[0]);
        assert_ne!(before[1], after[1]);
        assert_eq!(before[2], after[2]);
        let unknown = digest(&meta("/ws"), LOCK, MANIFEST, FILES, "nope", "").unwrap_err();
        assert_eq!(unknown, "CRATE_DIGEST_UNKNOWN_PACKAGE: nope");
    }

    #[test]
    fn the_digest_is_stable_across_runs_and_checkouts() {
        // spec: MEDULLA-CONTRACT-R075.2
        assert_eq!(all("/ws", FILES), all("/ws", FILES));
        assert_eq!(all("/ws", FILES), all("/elsewhere/checkout", FILES));
        let with_features = digest(&meta("/ws"), LOCK, MANIFEST, FILES, "leaf", "full").unwrap();
        assert_ne!(with_features, all("/ws", FILES)[0]);
        let bumped = LOCK.replace("abc", "def");
        assert_ne!(
            digest(&meta("/ws"), &bumped, MANIFEST, FILES, "leaf", "").unwrap(),
            all("/ws", FILES)[0]
        );
    }
}
