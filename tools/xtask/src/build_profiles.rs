//! MEDULLA-CONTRACT-R056.14: the Cargo build profiles keep iteration fast.
//!
//! Reads the root `Cargo.toml` profiles and the CI workflow and reports one finding per
//! deviation: `[profile.dev]` and `[profile.test]` need `codegen-units = 256`,
//! `incremental = true`, debug information no richer than line tables and `opt-level = 0`
//! for the workspace crates, with `opt-level = 1` for dependencies
//! (`MEDULLA-CONTRACT-R073.1`, `.2`) and `debug = false`; no build script or Cargo
//! configuration names `sccache` or a linker override (hard cutover, R056.14); the facade
//! `--timings` report is the uploaded artifact of job `gates-facade`.

use std::fs;
use std::path::Path;
use toml_edit::{DocumentMut, Item};

pub const NAME: &str = "build-profiles";
pub const SUMMARY: &str = "dev/test profiles, no compiler cache or linker override, and facade timings match the standard";

const CODEGEN_UNITS: i64 = 256;
const OWN_OPT_LEVEL: i64 = 0;
const DEPENDENCY_OPT_LEVEL: i64 = 1;
const LINE_TABLES: &str = "line-tables-only";
const CI_WORKFLOW: &str = ".github/workflows/ci.yml";
const CARGO_CONFIG: &str = ".cargo/config.toml";
/// Text that makes a build file name a compiler cache or an alternative linker.
const FORBIDDEN_BUILD_TEXT: [&str; 5] = [
    "sccache",
    "rustc-wrapper",
    "-fuse-ld",
    "linker =",
    "linker=",
];

pub fn run(root: &Path, _args: &[String]) -> Result<(), String> {
    let findings = profiles_match_the_standard(root)?;
    if findings.is_empty() {
        println!("build profiles match the standard");
        return Ok(());
    }
    Err(findings.join("\n"))
}

/// Whether a `debug` value is no richer than line tables.
fn lean_debug(item: Option<&Item>, allow_off: bool) -> bool {
    match item {
        Some(i) if i.as_str() == Some(LINE_TABLES) => true,
        Some(i) if allow_off => {
            i.as_integer() == Some(0)
                || i.as_bool() == Some(false)
                || matches!(i.as_str(), Some("none" | "line-directives-only"))
        }
        None => false,
        Some(_) => false,
    }
}

fn check_profile(doc: &DocumentMut, name: &str, allow_off: bool, findings: &mut Vec<String>) {
    let Some(profile) = doc.get("profile").and_then(|p| p.get(name)) else {
        findings.push(format!("Cargo.toml: [profile.{name}] is missing"));
        return;
    };
    if profile.get("codegen-units").and_then(Item::as_integer) != Some(CODEGEN_UNITS) {
        findings.push(format!(
            "[profile.{name}]: codegen-units must be {CODEGEN_UNITS}"
        ));
    }
    if profile.get("incremental").and_then(Item::as_bool) != Some(true) {
        findings.push(format!("[profile.{name}]: incremental must be true"));
    }
    if profile.get("opt-level").and_then(Item::as_integer) != Some(OWN_OPT_LEVEL) {
        findings.push(format!(
            "[profile.{name}]: opt-level must be {OWN_OPT_LEVEL} for the workspace crates"
        ));
    }
    let dependencies = profile
        .get("package")
        .and_then(|p| p.get("*"))
        .and_then(|p| p.get("opt-level"))
        .and_then(Item::as_integer);
    if dependencies != Some(DEPENDENCY_OPT_LEVEL) {
        findings.push(format!(
            "[profile.{name}.package.\"*\"]: opt-level must be {DEPENDENCY_OPT_LEVEL} for dependencies"
        ));
    }
    let table = profile.get("package").and_then(|p| p.get("*"));
    let dependencies = table
        .and_then(|p| p.get("opt-level"))
        .and_then(Item::as_integer);
    if table.and_then(|p| p.get("debug")).and_then(Item::as_bool) != Some(false) {
        findings.push(format!(
            "[profile.{name}.package.\"*\"]: debug must be false for dependencies"
        ));
    }
    if !lean_debug(profile.get("debug"), allow_off) {
        findings.push(format!(
            "[profile.{name}]: debug is richer than line tables"
        ));
    }
}

/// The text of one top-level (two-space indented) workflow job, or empty when absent.
fn job_block(workflow: &str, job: &str) -> String {
    let header = format!("  {job}:");
    let mut block = Vec::new();
    let mut inside = false;
    for line in workflow.lines() {
        if inside {
            let top_level =
                line.starts_with("  ") && !line.starts_with("   ") && !line.trim().is_empty();
            if top_level {
                break;
            }
        } else if line.trim_end() == header {
            inside = true;
        }
        if inside {
            block.push(line);
        }
    }
    block.join("\n")
}

/// Whether any non-comment line of a build file names a compiler cache or linker override.
fn names_forbidden_build_text(text: &str) -> Option<&'static str> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#') && !l.trim_start().starts_with("//"))
        .find_map(|l| FORBIDDEN_BUILD_TEXT.iter().copied().find(|w| l.contains(w)))
}

/// The Cargo configuration and every build script of the workspace, relative to `root`.
fn build_files(root: &Path) -> Vec<String> {
    let mut files = vec![CARGO_CONFIG.to_string(), "build.rs".to_string()];
    if let Ok(entries) = fs::read_dir(root.join("crates")) {
        let mut crates: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
        crates.sort();
        files.extend(
            crates
                .iter()
                .map(|c| format!("crates/{}/build.rs", c.to_string_lossy())),
        );
    }
    files
}

pub fn profiles_match_the_standard(root: &Path) -> Result<Vec<String>, String> {
    let manifest =
        fs::read_to_string(root.join("Cargo.toml")).map_err(|e| format!("Cargo.toml: {e}"))?;
    let doc: DocumentMut = manifest.parse().map_err(|e| format!("Cargo.toml: {e}"))?;
    let mut findings = Vec::new();
    check_profile(&doc, "dev", false, &mut findings);
    check_profile(&doc, "test", true, &mut findings);
    let workflow = fs::read_to_string(root.join(CI_WORKFLOW)).unwrap_or_default();
    for file in build_files(root) {
        let text = fs::read_to_string(root.join(&file)).unwrap_or_default();
        if let Some(word) = names_forbidden_build_text(&text) {
            findings.push(format!(
                "{file}: names `{word}`; no compiler cache or linker override is configured (R056.14)"
            ));
        }
    }
    let facade = job_block(&workflow, "gates-facade");
    if !facade.contains("--timings") || !facade.contains("upload-artifact") {
        findings.push(format!(
            "{CI_WORKFLOW}: job gates-facade must build with --timings and upload the report"
        ));
    }
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tempdir::Tree;

    const WORKFLOW: &str = "jobs:\n  gates-facade:\n    steps:\n      - run: cargo build --timings\n      - uses: actions/upload-artifact@v4\n";
    const GOOD: &str = "[profile.dev]\nopt-level = 0\ncodegen-units = 256\nincremental = true\ndebug = \"line-tables-only\"\n[profile.dev.package.\"*\"]\nopt-level = 1\ndebug = false\n[profile.test]\nopt-level = 0\ncodegen-units = 256\nincremental = true\ndebug = 0\n[profile.test.package.\"*\"]\nopt-level = 1\ndebug = false\n";

    #[test]
    fn profiles_match_the_standard_for_a_conforming_tree() {
        let t = Tree::new(&[("Cargo.toml", GOOD), (CI_WORKFLOW, WORKFLOW)]);
        assert_eq!(
            profiles_match_the_standard(t.path()).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_rich_debug_level_and_a_missing_timings_report_are_findings() {
        let bad = GOOD.replace("line-tables-only", "full");
        let t = Tree::new(&[
            ("Cargo.toml", &bad),
            (CI_WORKFLOW, "jobs:\n  gates-facade:\n    steps: []\n"),
        ]);
        let findings = profiles_match_the_standard(t.path()).unwrap();
        assert_eq!(findings.len(), 2, "{findings:#?}");
    }

    #[test]
    fn a_workspace_opt_level_other_than_zero_is_a_finding() {
        // spec: MEDULLA-CONTRACT-R073.2
        let dev_one = GOOD.replacen("opt-level = 0", "opt-level = 1", 1);
        let t = Tree::new(&[("Cargo.toml", &dev_one), (CI_WORKFLOW, WORKFLOW)]);
        let findings = profiles_match_the_standard(t.path()).unwrap();
        assert_eq!(findings.len(), 1, "{findings:#?}");
        let no_deps = GOOD.replace(
            "[profile.test.package.\"*\"]\nopt-level = 1\ndebug = false\n",
            "",
        );
        let t = Tree::new(&[("Cargo.toml", &no_deps), (CI_WORKFLOW, WORKFLOW)]);
        let findings = profiles_match_the_standard(t.path()).unwrap();
        assert_eq!(findings.len(), 1, "{findings:#?}");
    }

    #[test]
    fn a_dependency_table_without_debug_false_is_a_finding() {
        // spec: MEDULLA-CONTRACT-R073.2
        let no_debug = GOOD.replacen("opt-level = 1\ndebug = false\n", "opt-level = 1\n", 1);
        let t = Tree::new(&[("Cargo.toml", &no_debug), (CI_WORKFLOW, WORKFLOW)]);
        let findings = profiles_match_the_standard(t.path()).unwrap();
        assert_eq!(findings.len(), 1, "{findings:#?}");
        assert!(findings[0].contains("debug must be false"), "{findings:#?}");
    }

    #[test]
    fn a_compiler_cache_or_linker_override_in_a_build_file_is_a_finding() {
        // spec: MEDULLA-CONTRACT-R056.14
        let t = Tree::new(&[
            ("Cargo.toml", GOOD),
            (CI_WORKFLOW, WORKFLOW),
            (
                CARGO_CONFIG,
                "# sccache was removed\n[build]\nrustc-wrapper = \"sccache\"\n",
            ),
            (
                "build.rs",
                "fn main() { println!(\"cargo:rustc-link-arg=-fuse-ld=mold\"); }\n",
            ),
        ]);
        let findings = profiles_match_the_standard(t.path()).unwrap();
        assert_eq!(findings.len(), 2, "{findings:#?}");
        let commented = Tree::new(&[
            ("Cargo.toml", GOOD),
            (CI_WORKFLOW, WORKFLOW),
            (CARGO_CONFIG, "# rustc-wrapper = \"sccache\" was removed\n"),
        ]);
        assert!(profiles_match_the_standard(commented.path())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_workspace_opt_level_other_than_zero_is_a_finding() {
        // spec: MEDULLA-CONTRACT-R073.2
        let dev_one = GOOD.replacen("opt-level = 0", "opt-level = 1", 1);
        let t = Tree::new(&[("Cargo.toml", &dev_one), (CI_WORKFLOW, WORKFLOW)]);
        let findings = profiles_match_the_standard(t.path()).unwrap();
        assert_eq!(findings.len(), 1, "{findings:#?}");
        let no_deps = GOOD.replace("[profile.test.package.\"*\"]\nopt-level = 1\n", "");
        let t = Tree::new(&[("Cargo.toml", &no_deps), (CI_WORKFLOW, WORKFLOW)]);
        let findings = profiles_match_the_standard(t.path()).unwrap();
        assert_eq!(findings.len(), 1, "{findings:#?}");
    }

    #[test]
    fn profiles_match_the_standard_holds_for_this_repository() {
        // spec: MEDULLA-CONTRACT-R056.14
        let findings = profiles_match_the_standard(&crate::workspace_root()).unwrap();
        assert!(findings.is_empty(), "{findings:#?}");
    }
}
