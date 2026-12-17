"""MEDULLA-FINANCE-PRIMITIVES-R900.6.1: the nightly sizes cargo jobs to the runner.

The workflow is parsed, not run. The cgroup-build-jobs step must sit before
the benchmark step, so cargo sizes parallel compile jobs from the runner's
cgroup quota instead of the CPU count. An LTO release compile at one job per
core exhausts the warm runner memory and rustc is SIGKILLed.
"""

from __future__ import annotations

from pathlib import Path

import pytest
import yaml

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = ROOT / ".github/workflows/nightly-finance-budgets.yml"
SIZING_STEP = "./.github/actions/cgroup-build-jobs"
BENCH_STEP = "Run the finance budget benchmark"


def test_the_finance_nightly_sizes_cargo_jobs_to_the_runner() -> None:
    # spec: MEDULLA-FINANCE-PRIMITIVES-R900.6.1
    workflow = yaml.safe_load(WORKFLOW.read_text(encoding="utf-8"))
    steps = workflow["jobs"]["finance-budgets"]["steps"]
    uses = [str(step.get("uses", "")) for step in steps]
    assert SIZING_STEP in uses, (
        "the finance nightly must run the cgroup-build-jobs step"
    )
    sizing_at = uses.index(SIZING_STEP)
    names = [str(step.get("name", "")) for step in steps]
    assert BENCH_STEP in names, "the finance nightly must keep its benchmark step"
    bench_at = names.index(BENCH_STEP)
    assert sizing_at < bench_at, "the sizing step must run before the benchmark"
