"""Pull-request affected-crate selection wiring (spec MEDULLA-CONTRACT-R053.7).

The selection itself is `cargo xtask ci-affected-crates`; its cases are Rust
tests in tools/xtask.
"""

from __future__ import annotations

import pathlib

import pytest
import yaml

ROOT = pathlib.Path(__file__).resolve().parents[1]
pytestmark = pytest.mark.no_engine
SPLIT = ("ci-select", "ci-lint", "ci-checks", "ci-rust")


@pytest.mark.spec("MEDULLA-CONTRACT-R053.7")
def test_pull_request_runs_one_gate() -> None:
    ci = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8"))
    jobs = ci["jobs"]
    assert jobs["ci-select"]["name"] == "CI select"
    assert jobs["ci-select"]["if"] == (
        "(github.event_name == 'pull_request' || (github.event_name == 'push'"
        " && github.ref == 'refs/heads/main'))"
        " && needs.pr-scope.outputs.attested != 'true'"
    )
    for split in SPLIT:
        assert split in jobs["ci-required"]["needs"]
    assert jobs["light-gates"]["if"] == "github.event_name != 'pull_request'"
    assert jobs["changes"]["if"] == (
        "(github.event_name == 'schedule'"
        " || github.event_name == 'workflow_dispatch'"
        " || startsWith(github.ref, 'refs/tags/v'))"
    )
    # Security runs with the full matrix (nightly, tags, dispatch), not per PR.
    assert "refs/tags/v" in jobs["security"]["if"]
    script = "\n".join(
        s.get("run", "") for split in SPLIT for s in jobs[split]["steps"]
    )
    assert "xtask ci-affected-crates" in script
    assert "--from-ref" in script and "spec-trailers" in script
    assert "cargo nextest run" in script and "cargo clippy" in script
    # A pull request tests what it changed and only compile-checks direct dependents.
    assert "{checkonly}" in script and "cargo check --locked" in script
    assert "--transitive" in script
    runs_on = jobs["ci-select"]["runs-on"]
    for needle in (
        "MEDULLA_WARM_CI_RUNNER",
        "head.repo.full_name",
        "medulla-warm",
        "dependabot[bot]",
        "'ubuntu-24.04'",
    ):
        assert needle in runs_on
    assert "arbora-ci-trusted" not in runs_on
    assert "CARGO_TARGET_DIR=" in script
    assert "sccache" not in script.lower() and "RUSTC_WRAPPER" not in script


@pytest.mark.spec("MEDULLA-CONTRACT-R053.7.2")
def test_pr_spec_only_decision_uses_the_crate_selection() -> None:
    ci = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8"))
    for job in ("pr-scope", "ci-select"):
        script = "\n".join(s.get("run", "") for s in ci["jobs"][job]["steps"])
        assert "xtask ci-affected-crates" in script
    steps = {s.get("id"): s for s in ci["jobs"]["ci-select"]["steps"]}
    assert "spec-scope" in steps
    assert "steps.spec-scope.outputs.scope" in steps["crates"]["if"]


@pytest.mark.spec("MEDULLA-CONTRACT-R053.7.3")
def test_both_lock_files_are_checked_on_every_run() -> None:
    ci = yaml.safe_load((ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8"))
    jobs = ci["jobs"]
    job = jobs["lock-freshness"]
    # No event or path condition: a pull request and a push to main always run it.
    assert "if" not in job
    runs = [step.get("run", "") for step in job["steps"]]
    assert "uv lock --check" in runs
    assert any("cargo metadata --locked" in run and "--no-deps" in run for run in runs)
    required = jobs["ci-required"]
    assert "lock-freshness" in required["needs"]
    gate = required["steps"][0]
    assert gate["env"]["LOCK_FRESHNESS_RESULT"] == "${{ needs.lock-freshness.result }}"
    script = gate["run"]
    check = '[[ "$LOCK_FRESHNESS_RESULT" == success ]]'
    # The lock check is required before any event-specific branch can exit early.
    assert check in script
    assert script.index(check) < script.index("exit 0")
