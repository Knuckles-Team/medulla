//! MEDULLA-IDENTITY-R762 census: no code mints a fixed service actor
//! outside the job runner.
//!
//! The standing service-identity mechanism is removed: the
//! `ServiceGraphGrant` type and the `ensure_exact_graph_grant` helper of
//! `crates/medulla-server-api-knob-config/src/service_grant.rs` are gone
//! with the whole module (MEDULLA-IDENTITY-R760.1's Shape: the module goes
//! with MEDULLA-IDENTITY-R762, which deletes its `ServiceGraphGrant` type).
//! The tenant-graph writers that held a standing grant — the CDC impact
//! watch, the namespace migration and the agent library projection, the
//! schedule tick and the lake lineage — act as jobs under their
//! originator's authority (MEDULLA-IDENTITY-R765.5) and read tenant graphs
//! through the recorded owning tenant and the originator's role
//! (MEDULLA-IDENTITY-R765.3); no service grant replaces any of them.
//!
//! The scan forbids, in every Rust source outside `crates/medulla-h-jobs`
//! (the job runner's own crate, which the rule names as the one home of
//! job-context minting):
//! * the removed `ServiceGraphGrant` type by name, in any position — a
//!   use, an import, a re-export or a doc link;
//! * the removed `ensure_exact_graph_grant` helper by name;
//! * the removed `service_grant` module by its qualified path
//!   (`service_grant::`) or module declaration, so neither a re-export nor
//!   a re-entry of the module carries the mechanism elsewhere.
//!
//! What the scan does NOT forbid, because this row's own precondition owns
//! them: the claim-shape mints that remain until every actor of
//! `research.md` runs as a job (`MEDULLA-PLACEMENT-R790.3`) and the
//! auxiliary surfaces await their per-credential principal
//! (`MEDULLA-IDENTITY-R762`'s request-surface half). A `service:`/`engine:`
//! string that names a job's runner, acting host or principal inside a
//! job record is not the construction of a service identity.

use std::fs;
use std::path::{Path, PathBuf};

/// The one crate the rule exempts: the job runner's own crate.
const JOB_RUNNER: &str = "crates/medulla-h-jobs/";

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

// spec: MEDULLA-IDENTITY-R762
#[test]
fn service_identities_are_built_only_in_the_job_runner() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest
        .join("../../..")
        .canonicalize()
        .expect("the repository root");
    let self_path = manifest
        .join("tests/no_service_actor_minting.rs")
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
        if rel.starts_with(JOB_RUNNER) {
            continue;
        }
        let text = fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        for (line_no, line) in text.lines().enumerate() {
            let mut refuse = |why: &str| findings.push(format!("{}:{}: {why}", rel, line_no + 1));
            if line.contains("ServiceGraphGrant") {
                refuse("the removed standing service-grant type must not return");
            }
            if line.contains("ensure_exact_graph_grant") {
                refuse("the removed standing service-grant helper must not return");
            }
            if line.contains("service_grant::") || line.contains("mod service_grant") {
                refuse("the removed service_grant module must not return");
            }
        }
    }
    assert!(
        findings.is_empty(),
        "MEDULLA-IDENTITY-R762: no code mints a fixed service actor outside \
         the job runner; the tenant-graph writers act as jobs under their \
         originator's authority and the recorded owning tenant decides, \
         and no service grant replaces any of them:\n{}",
        findings.join("\n")
    );
}
