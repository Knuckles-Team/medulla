//! MEDULLA-IDENTITY-R765.2 census: no owner is derived from a graph name.
//!
//! The two name parsers are removed and must not return: the strip half of
//! the tenancy rules' `tenant_graph` builder, and the isolation layer's
//! `tenant__<slug>__<base>` parser. Every resolution of which tenant a graph
//! belongs to reads the recorded owning tenant of MEDULLA-IDENTITY-R765.1:
//! the registry entry's owner record, decided at the chokepoint of
//! MEDULLA-IDENTITY-R765.3 and by the read path's recorded tenant reach.
//!
//! The one exception is the one-time upgrade step of MEDULLA-IDENTITY-R765.6
//! (`crates/medulla-persistence-ops/src/store_upgrade/owner_record.rs`) —
//! the one and only read of a graph name for ownership, and the only file
//! that may inspect the `tenant__` name prefix.
//!
//! The scan forbids, in every Rust source outside that upgrade step:
//! * the removed parsers by name — the qualified `tenancy::graph_tenant`
//!   path and any `fn graph_tenant(` definition, plus
//!   `tenant_slug_from_graph_name`;
//! * prefix inspection — `strip_prefix`/`starts_with`/`ends_with`/`contains`
//!   called with the `tenant__` literal or either prefix constant, the shape
//!   every name-based owner derivation takes;
//! * the `TENANT_GRAPH_PREFIX` / `TENANT_NAME_PREFIX` constants outside
//!   their one home (the id-to-name builder of `tenancy` and the upgrade
//!   step), so neither a re-export nor a redefinition carries the prefix
//!   elsewhere.
//!
//! What the scan does NOT forbid, because MEDULLA-IDENTITY-R765.2 keeps it:
//! `tenant_graph` and `TenantTree::accessible_graphs` build storage keys FROM
//! recorded tenant ids — the id-to-name direction is construction, not
//! ownership resolution. Graph names appearing as data in fixtures are keys,
//! not decisions.

use std::fs;
use std::path::{Path, PathBuf};

/// The one file the spec exempts: MEDULLA-IDENTITY-R765.6's upgrade step.
const UPGRADE_STEP: &str = "crates/medulla-persistence-ops/src/store_upgrade/owner_record.rs";
/// The id-to-name builder's home: MEDULLA-IDENTITY-R765.2 keeps
/// `tenant_graph`/`accessible_graphs` constructing storage keys from recorded
/// ids, so the graph-name prefix constant stays defined there and nowhere
/// else.
const BUILDER_HOME: &str = "crates/medulla-identity-core-types-relations/src/tenancy.rs";

/// Every `.rs` source under one engine tree of the repository.
fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Inspects the `tenant__` name prefix: the shape of a name-based owner
/// derivation. Only MEDULLA-IDENTITY-R765.6's upgrade step may do it.
fn inspects_name_prefix(line: &str) -> bool {
    ["strip_prefix", "starts_with", "ends_with", "contains"]
        .iter()
        .any(|method| {
            line.contains(&format!("{method}("))
                && (line.contains("\"tenant__\"")
                    || line.contains("TENANT_GRAPH_PREFIX")
                    || line.contains("TENANT_NAME_PREFIX"))
        })
}

// spec: MEDULLA-IDENTITY-R765.2
#[test]
fn no_graph_name_parser_remains() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest
        .join("../../..")
        .canonicalize()
        .expect("the repository root");
    let self_path = manifest
        .join("tests/no_graph_name_parsing.rs")
        .canonicalize()
        .expect("this census file");

    let mut sources = Vec::new();
    for tree in ["crates", "src", "tests"] {
        rust_sources(&root.join(tree), &mut sources);
    }
    assert!(!sources.is_empty(), "the census found no sources to scan");

    let mut findings: Vec<String> = Vec::new();
    for path in &sources {
        if *path == self_path {
            continue;
        }
        let rel = path
            .strip_prefix(&root)
            .expect("a scanned source is under the repository root")
            .to_string_lossy()
            .replace('\\', "/");
        let text = fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        let exempt = rel == UPGRADE_STEP;
        for (line_no, line) in text.lines().enumerate() {
            let mut refuse = |why: &str| findings.push(format!("{}:{}: {why}", rel, line_no + 1));
            if line.contains("tenant_slug_from_graph_name") {
                refuse("the removed isolation name parser must not return");
            }
            if line.contains("tenancy::graph_tenant") || line.contains("fn graph_tenant(") {
                refuse("the removed tenancy name parser must not return");
            }
            if !exempt && inspects_name_prefix(line) {
                refuse("inspects the tenant__ name prefix to resolve a graph name");
            }
            let home = if line.contains("TENANT_GRAPH_PREFIX") {
                Some(BUILDER_HOME)
            } else if line.contains("TENANT_NAME_PREFIX") {
                Some(UPGRADE_STEP)
            } else {
                None
            };
            if let Some(home) = home.filter(|home| rel != *home) {
                refuse(&format!(
                    "a tenant__ name-prefix constant outside its one home ({home})"
                ));
            }
        }
    }
    assert!(
        findings.is_empty(),
        "MEDULLA-IDENTITY-R765.2: no owner may be derived from a graph name; \
         the recorded owning tenant of MEDULLA-IDENTITY-R765.1 decides instead, \
         and the one exception is MEDULLA-IDENTITY-R765.6's upgrade step:\n{}",
        findings.join("\n")
    );
}
