"""MEDULLA-CONTRACT-R075.5: the `ci` job is split into parallel required jobs."""

from __future__ import annotations

from pathlib import Path

import pytest
import yaml

pytestmark = pytest.mark.no_engine

WORKFLOW = Path(__file__).resolve().parents[1] / ".github/workflows/ci.yml"
SPLIT = ("ci-select", "ci-lint", "ci-checks", "ci-rust")


def _needs(job: dict) -> set[str]:
    value = job.get("needs", [])
    return {value} if isinstance(value, str) else set(value)


@pytest.mark.spec("MEDULLA-CONTRACT-R075.5")
def test_ci_required_needs_every_split_job_and_the_matrix_reads_the_select_output() -> (
    None
):
    jobs = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))["jobs"]
    assert "ci" not in jobs
    required = jobs["ci-required"]
    assert set(SPLIT) <= _needs(required)
    env = required["steps"][0]["env"]
    for name in SPLIT:
        assert env[f"{name.upper().replace('-', '_')}_RESULT"] == (
            f"${{{{ needs.{name}.result }}}}"
        )
    assert env["RUST_SELECTED"] == "${{ needs.ci-select.outputs.rust }}"
    rust = jobs["ci-rust"]
    assert _needs(rust) == {"pr-scope", "ci-select"}
    assert rust["strategy"]["fail-fast"] is False
    assert rust["strategy"]["matrix"]["run"] == (
        "${{ fromJSON(needs.ci-select.outputs.runs) }}"
    )
    assert "needs.ci-select.outputs.rust == 'true'" in rust["if"]
    assert jobs["ci-select"]["outputs"]["runs"].startswith(
        "${{ steps.crates.outputs.runs"
    )
    for name in ("ci-lint", "ci-checks"):
        assert _needs(jobs[name]) == {"pr-scope"}, name  # parallel with ci-select
    # The runner choice and the event condition are one anchor shared by all four.
    for name in SPLIT:
        assert jobs[name]["runs-on"] == jobs["ci-select"]["runs-on"], name
    assert jobs["ci-lint"]["if"] == jobs["ci-select"]["if"]
    gate = required["steps"][0]["run"]
    assert '[[ "$RUST_SELECTED" == true ]]' in gate
    assert "no Rust run selected" in gate
