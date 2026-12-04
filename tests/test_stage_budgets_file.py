"""MEDULLA-CONTRACT-R075.7: stage budgets exist and only fall."""

from __future__ import annotations

import subprocess
from pathlib import Path

import pytest
import tomllib
import yaml

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
BUDGETS = ".config/stage-budgets.toml"
STAGES = ("lint", "checks", "clippy", "nextest", "ci-pr-total")


def _budgets(text: str) -> dict:
    return tomllib.loads(text)


def _raised(base: dict, now: dict) -> list[str]:
    """`STAGE_BUDGET_RAISED: <stage>` for every budget above the merge base."""
    return [
        f"STAGE_BUDGET_RAISED: {stage}"
        for stage, row in now.items()
        if stage in base and row["seconds"] > base[stage]["seconds"]
    ]


@pytest.mark.spec("MEDULLA-CONTRACT-R075.7")
def test_every_ci_stage_has_a_budget_and_none_is_raised() -> None:
    now = _budgets((ROOT / BUDGETS).read_text(encoding="utf-8"))
    assert set(now) == set(STAGES)
    for stage, row in now.items():
        assert isinstance(row["seconds"], int) and row["seconds"] > 0, stage
        assert row["host"], stage
    assert _raised({"lint": {"seconds": 100}}, {"lint": {"seconds": 101}}) == [
        "STAGE_BUDGET_RAISED: lint"
    ]
    shown = subprocess.run(
        ["git", "show", f"origin/main:{BUDGETS}"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if shown.returncode == 0:  # a budget file exists on the merge base
        assert _raised(_budgets(shown.stdout), now) == []


@pytest.mark.spec("MEDULLA-CONTRACT-R075.7")
def test_every_split_ci_job_records_its_stage_time_as_an_artifact() -> None:
    jobs = yaml.safe_load(
        (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
    )["jobs"]
    stages = {"ci-lint": "lint", "ci-checks": "checks", "ci-rust": "rust"}
    for name, stage in stages.items():
        steps = jobs[name]["steps"]
        record = next(s for s in steps if s.get("name") == "Record the stage time")
        assert record["if"] == "always()" and record["env"]["STAGE"] == stage
        upload = steps[-1]
        assert upload["uses"].startswith("actions/upload-artifact@")
        assert upload["with"]["name"].startswith("stage-times-")
        assert any(s.get("name") == "Record the stage start" for s in steps), name


@pytest.mark.spec("MEDULLA-CONTRACT-R075.7")
def test_the_final_step_reads_the_file_with_the_declared_margin() -> None:
    jobs = yaml.safe_load(
        (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
    )["jobs"]
    steps = jobs["ci-required"]["steps"]
    enforce = next(s for s in steps if s.get("name") == "Enforce the stage budgets")
    assert (
        "pipelines-hook stage-budget --file .config/stage-budgets.toml --margin 20"
        in enforce["run"]
    )
    assert "--base" in enforce["run"]  # a raised budget fails
    assert steps.index(enforce) > 0  # after the blocking-result step
