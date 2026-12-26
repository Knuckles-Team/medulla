//! The workspace members as `cargo metadata` lists them, for the checks that read every crate.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What a check needs of one member's manifest.
#[derive(Clone, Debug, Default)]
pub struct Member {
    pub name: String,
    /// The directory of its `Cargo.toml`.
    pub dir: PathBuf,
    pub description: String,
    pub authors: Vec<String>,
    /// Whether `cargo publish` accepts it, to any registry.
    pub publishable: bool,
}

/// Every member, by name.
pub fn read(root: &Path) -> Result<Vec<Member>, String> {
    let out = Command::new("cargo")
        .args(["metadata", "--no-deps", "--locked", "--format-version", "1"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("CANNOT RUN: cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "CANNOT RUN: cargo metadata failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let meta: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("CANNOT RUN: cargo metadata output: {e}"))?;
    let packages = meta["packages"]
        .as_array()
        .ok_or("CANNOT RUN: cargo metadata has no packages")?;
    let mut found: Vec<Member> = packages.iter().filter_map(member).collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

fn member(package: &Value) -> Option<Member> {
    let texts = |value: &Value| -> Vec<String> {
        let list = value.as_array().into_iter().flatten();
        list.filter_map(|v| v.as_str().map(str::to_owned)).collect()
    };
    Some(Member {
        name: package["name"].as_str()?.to_owned(),
        dir: PathBuf::from(package["manifest_path"].as_str()?)
            .parent()?
            .to_path_buf(),
        description: package["description"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        authors: texts(&package["authors"]),
        // `publish = false` is an empty registry list; no key is null.
        publishable: package["publish"]
            .as_array()
            .is_none_or(|list| !list.is_empty()),
    })
}

/// The report of a check over the members: every finding, or how many were read.
pub fn verdict(checked: usize, findings: Vec<String>) -> Result<usize, String> {
    if checked == 0 {
        return Err("CANNOT RUN: the workspace lists no members".to_owned());
    }
    if findings.is_empty() {
        return Ok(checked);
    }
    Err(findings
        .iter()
        .map(|finding| format!("  {finding}"))
        .collect::<Vec<_>>()
        .join("\n"))
}
