//! `cargo xtask crate-isolation [--clippy] [--shard K/N]`: every workspace crate builds alone.
//!
//! Whole-workspace builds unify cargo features, so a crate that relies on a feature another
//! member enables compiles there yet fails when built by itself. This check runs
//! `cargo check --locked -p <crate> --all-targets` (and, with `--clippy`,
//! `cargo clippy --locked -p <crate> --all-targets -- -D warnings`) once per member, each as its
//! own invocation, and fails listing every crate that does not build alone. Heavy: run it on a
//! build host, nightly or per tag, not per pull request. `--shard K/N` checks every N-th crate
//! starting at the K-th, so N jobs with K = 1 to N check each crate exactly once.

use serde_json::Value;
use std::path::Path;
use std::process::Command;

pub const NAME: &str = "crate-isolation";
pub const SUMMARY: &str = "every workspace crate builds alone with its own default features";

fn members(root: &Path) -> Result<Vec<String>, String> {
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
    let mut names: Vec<String> = meta["packages"]
        .as_array()
        .ok_or("CANNOT RUN: cargo metadata has no packages")?
        .iter()
        .filter_map(|p| p["name"].as_str().map(str::to_owned))
        .collect();
    names.sort();
    Ok(names)
}

fn builds_alone(root: &Path, krate: &str, clippy: bool) -> bool {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(root);
    if clippy {
        cmd.args([
            "clippy",
            "--locked",
            "-p",
            krate,
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]);
    } else {
        cmd.args(["check", "--locked", "-p", krate, "--all-targets"]);
    }
    cmd.status().is_ok_and(|s| s.success())
}

/// The `K/N` of `--shard`, or `1/1` when the flag is absent.
fn shard(args: &[String]) -> Result<(usize, usize), String> {
    let Some(at) = args.iter().position(|a| a == "--shard") else {
        return Ok((1, 1));
    };
    args.get(at + 1)
        .and_then(|value| value.split_once('/'))
        .and_then(|(k, n)| Some((k.parse().ok()?, n.parse().ok()?)))
        .filter(|(k, n)| (1..=*n).contains(k))
        .ok_or_else(|| "CANNOT RUN: --shard takes K/N with 1 <= K <= N".to_owned())
}

fn shard_members(names: Vec<String>, (k, n): (usize, usize)) -> Vec<String> {
    names.into_iter().skip(k - 1).step_by(n).collect()
}

pub fn run(root: &Path, args: &[String]) -> Result<(), String> {
    let clippy = args.iter().any(|a| a == "--clippy");
    let names = shard_members(members(root)?, shard(args)?);
    let mut failed = Vec::new();
    for name in &names {
        eprintln!("crate-isolation: {name}");
        if !builds_alone(root, name, false) || (clippy && !builds_alone(root, name, true)) {
            failed.push(name.clone());
        }
    }
    if failed.is_empty() {
        println!(
            "crate-isolation: PASS: {} crate(s) each build alone",
            names.len()
        );
        return Ok(());
    }
    Err(format!(
        "  {} of {} crate(s) do not build alone: {}",
        failed.len(),
        names.len(),
        failed.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| (*v).to_owned()).collect()
    }

    #[test]
    fn the_shards_check_every_crate_exactly_once() {
        let names: Vec<String> = (0..7).map(|i| format!("crate-{i}")).collect();
        let mut seen: Vec<String> = (1..=3)
            .flat_map(|k| shard_members(names.clone(), (k, 3)))
            .collect();
        seen.sort();
        assert_eq!(seen, names);
        assert_eq!(shard_members(names.clone(), (1, 1)), names);
    }

    #[test]
    fn a_malformed_shard_refuses() {
        assert_eq!(shard(&args(&["--clippy"])), Ok((1, 1)));
        assert_eq!(shard(&args(&["--shard", "2/3"])), Ok((2, 3)));
        for bad in ["0/3", "4/3", "1/0", "2", "a/b"] {
            assert!(shard(&args(&["--shard", bad])).is_err(), "{bad}");
        }
        assert!(shard(&args(&["--shard"])).is_err());
    }
}
