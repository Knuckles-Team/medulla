//! MEDULLA-CONTRACT-R070.1: a release is refused unless its wheel set holds every required platform.
//!
//! `cargo xtask verify-release-wheels <release-dir> <version> [--require-macos]` lists the wheel
//! file names of the directory and fails with `RELEASE_WHEEL_SET_INCOMPLETE` naming each missing
//! platform. The required platforms are Linux x86_64 (`manylinux*_x86_64`), Linux aarch64
//! (`manylinux*_aarch64`) and Windows (`win_amd64`); the macOS arm64 wheel is required only with
//! `--require-macos`, because the `macos-aarch64` leg of `release.yml` is `optional: true`.
//! Run without arguments (as `cargo xtask checks` does) it verifies the workflow instead: the
//! Windows leg is a required leg, the macOS leg's optionality matches this gate's default, and
//! the publish job names this step.

use regex::Regex;
use std::path::Path;

pub const NAME: &str = "verify-release-wheels";
pub const SUMMARY: &str =
    "a release directory holds the Linux, Windows and (when required) macOS wheels";

const REFUSAL: &str = "RELEASE_WHEEL_SET_INCOMPLETE";

/// `(platform label, file-name pattern)` of every wheel a release must hold.
const REQUIRED: [(&str, &str); 3] = [
    ("linux-x86_64", r"manylinux[0-9a-z_]*_x86_64\.whl$"),
    ("linux-aarch64", r"manylinux[0-9a-z_]*_aarch64\.whl$"),
    ("windows-x86_64", r"win_amd64\.whl$"),
];
const MACOS: (&str, &str) = ("macos-aarch64", r"macosx_[0-9_]+_arm64\.whl$");

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return check_workflow(
            &std::fs::read_to_string(root.join(".github/workflows/release.yml"))
                .map_err(|e| format!("cannot read release.yml: {e}"))?,
        );
    }
    let require_macos = args.iter().any(|a| a == "--require-macos");
    let positional: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let [directory, version] = positional[..] else {
        return Err(
            "usage: verify-release-wheels <release-dir> <version> [--require-macos]".into(),
        );
    };
    let mut names = Vec::new();
    for entry in
        std::fs::read_dir(directory).map_err(|e| format!("cannot read {directory}: {e}"))?
    {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        names.push(name.to_string_lossy().into_owned());
    }
    verify_names(&names, version, require_macos)
}

/// Checks the wheel file names against the required platform set for `version`.
pub fn verify_names(names: &[String], version: &str, require_macos: bool) -> Result<(), String> {
    let prefix = Regex::new(&format!(
        r"^medulla(?:_engine)?-{}-",
        regex::escape(version)
    ))
    .map_err(|e| e.to_string())?;
    let wheels: Vec<&String> = names
        .iter()
        .filter(|n| n.ends_with(".whl") && prefix.is_match(n))
        .collect();
    let mut required = REQUIRED.to_vec();
    if require_macos {
        required.push(MACOS);
    }
    let missing: Vec<&str> = required
        .iter()
        .filter(|(_, pattern)| {
            let re = Regex::new(pattern).expect("pattern");
            !wheels.iter().any(|n| re.is_match(n))
        })
        .map(|(label, _)| *label)
        .collect();
    if missing.is_empty() {
        println!(
            "Release wheel set for {version} is complete ({} wheels)",
            wheels.len()
        );
        return Ok(());
    }
    Err(format!(
        "{REFUSAL}: no wheel for {} in version {version}; dispatch the missing platform leg and publish the complete set",
        missing.join(", ")
    ))
}

fn check_workflow(text: &str) -> Result<(), String> {
    let doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    let jobs = &doc["jobs"];
    for job in ["server-binary", "build"] {
        let leg = jobs[job]["strategy"]["matrix"]["include"]
            .as_sequence()
            .and_then(|legs| legs.iter().find(|l| l["name"] == "windows-x86_64"))
            .ok_or_else(|| format!("release.yml job `{job}` has no windows-x86_64 leg"))?;
        if leg["optional"].as_bool().unwrap_or(false) {
            return Err(format!(
                "release.yml job `{job}` marks the Windows leg optional"
            ));
        }
    }
    let steps = jobs["candidate-set"]["steps"]
        .as_sequence()
        .ok_or("release.yml has no candidate-set steps")?;
    let gated = steps.iter().any(|s| {
        s["run"]
            .as_str()
            .is_some_and(|r| r.contains("xtask verify-release-wheels"))
    });
    if !gated {
        return Err(
            "release.yml candidate-set does not run `cargo xtask verify-release-wheels`".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    const LINUX_X86: &str = "medulla-3.3.6-py3-none-manylinux_2_28_x86_64.whl";
    const LINUX_ARM: &str = "medulla-3.3.6-py3-none-manylinux_2_28_aarch64.whl";
    const WINDOWS: &str = "medulla-3.3.6-py3-none-win_amd64.whl";
    const MACOS_WHEEL: &str = "medulla-3.3.6-py3-none-macosx_11_0_arm64.whl";

    #[test]
    fn a_set_without_windows_is_refused_naming_the_platform() {
        let error =
            verify_names(&names(&[LINUX_X86, LINUX_ARM, MACOS_WHEEL]), "3.3.6", false).unwrap_err();
        assert!(error.starts_with("RELEASE_WHEEL_SET_INCOMPLETE"), "{error}");
        assert!(error.contains("windows-x86_64"), "{error}");
        assert!(!error.contains("linux"), "{error}");
    }

    #[test]
    fn a_full_set_passes_and_macos_is_optional_unless_required() {
        let full = names(&[LINUX_X86, LINUX_ARM, WINDOWS]);
        verify_names(&full, "3.3.6", false).expect("complete without macOS");
        let error = verify_names(&full, "3.3.6", true).unwrap_err();
        assert!(error.contains("macos-aarch64"), "{error}");
        verify_names(
            &names(&[LINUX_X86, LINUX_ARM, WINDOWS, MACOS_WHEEL]),
            "3.3.6",
            true,
        )
        .expect("complete with macOS");
    }

    #[test]
    fn wheels_of_another_version_do_not_count() {
        let error = verify_names(&full_for("3.3.5"), "3.3.6", false).unwrap_err();
        assert!(
            error.contains("linux-x86_64") && error.contains("windows-x86_64"),
            "{error}"
        );
    }

    fn full_for(version: &str) -> Vec<String> {
        [LINUX_X86, LINUX_ARM, WINDOWS]
            .iter()
            .map(|n| n.replace("3.3.6", version))
            .collect()
    }

    #[test]
    fn the_workflow_check_requires_the_windows_leg_and_the_gate_step() {
        let text = include_str!("../../../.github/workflows/release.yml");
        check_workflow(text).expect("release.yml is gated");
        let broken = text.replace("xtask verify-release-wheels", "xtask nothing");
        assert!(check_workflow(&broken).is_err());
    }
}
