//! `cargo xtask test-layout`: every workspace package declares at most one integration-test
//! target (MEDULLA-CONTRACT-R074.4).
//!
//! Rustc and the linker pay once per test target, so a package keeps its integration tests
//! as modules of one `tests/integration.rs` (MEDULLA-CONTRACT-R074.1). The check reads
//! `cargo metadata --no-deps`, counts the targets whose kind holds `test` per workspace
//! member and fails listing each member with more than one. A forgotten test file is the
//! `orphan-modules` check's territory and is not repeated here.

use serde_json::Value;
use std::path::Path;
use std::process::Command;

pub const NAME: &str = "test-layout";
pub const SUMMARY: &str = "every workspace package declares at most one integration-test target";

/// The most integration-test targets one package may declare.
const MAX_TEST_TARGETS: usize = 1;

/// One finding per member that declares more than [`MAX_TEST_TARGETS`] test targets.
pub fn over_budget(metadata: &Value) -> Vec<String> {
    let mut findings: Vec<String> = metadata["packages"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|package| {
            let name = package["name"].as_str()?;
            let count = package["targets"]
                .as_array()?
                .iter()
                .filter(|t| {
                    t["kind"]
                        .as_array()
                        .is_some_and(|kinds| kinds.iter().any(|k| k == "test"))
                })
                .count();
            (count > MAX_TEST_TARGETS).then(|| {
                format!(
                    "TEST_TARGETS_PER_PACKAGE: {name} declares {count} integration test targets (max {MAX_TEST_TARGETS}); merge them as modules of tests/integration.rs"
                )
            })
        })
        .collect();
    findings.sort();
    findings
}

fn metadata(root: &Path) -> Result<Value, String> {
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
    serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("CANNOT RUN: cargo metadata output: {e}"))
}

pub fn run(root: &Path, _args: &[String]) -> Result<(), String> {
    let meta = metadata(root)?;
    let findings = over_budget(&meta);
    if findings.is_empty() {
        println!("test-layout: PASS: every package declares at most {MAX_TEST_TARGETS} integration-test target");
        return Ok(());
    }
    Err(findings.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn repository() -> Value {
        metadata(&crate::workspace_root()).expect("cargo metadata of this workspace")
    }

    fn test_targets(meta: &Value, package: &str) -> Vec<String> {
        meta["packages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["name"] == package)
            .flat_map(|p| p["targets"].as_array().unwrap().iter())
            .filter(|t| t["kind"].as_array().unwrap().iter().any(|k| k == "test"))
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn medulla_engine_has_one_integration_target() {
        // spec: MEDULLA-CONTRACT-R074.1
        assert_eq!(
            test_targets(&repository(), "medulla-engine"),
            vec!["integration".to_owned()]
        );
    }

    #[test]
    fn medulla_plan_has_one_integration_target() {
        // spec: MEDULLA-CONTRACT-R074.2
        assert_eq!(
            test_targets(&repository(), "medulla-plan"),
            vec!["integration".to_owned()]
        );
    }

    #[test]
    fn every_workspace_package_has_at_most_one_integration_target() {
        // spec: MEDULLA-CONTRACT-R074.3, MEDULLA-CONTRACT-R074.4
        let findings = over_budget(&repository());
        assert!(findings.is_empty(), "{findings:#?}");
    }

    #[test]
    fn a_package_with_two_test_targets_is_a_finding() {
        // spec: MEDULLA-CONTRACT-R074.4
        let meta = json!({"packages": [
            {"name": "one", "targets": [{"kind": ["lib"]}, {"kind": ["test"]}]},
            {"name": "two", "targets": [{"kind": ["test"]}, {"kind": ["test"]}]},
        ]});
        let findings = over_budget(&meta);
        assert_eq!(findings.len(), 1, "{findings:#?}");
        assert!(findings[0].starts_with("TEST_TARGETS_PER_PACKAGE: two declares 2 "));
    }
}
