"""MEDULLA-CONTRACT-R074.6: the parallel job count follows machine memory."""

from __future__ import annotations

import os
import subprocess
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "cargo_jobs.sh"


def _jobs(
    *args: str, ram: str = "64", cpus: str = "16"
) -> subprocess.CompletedProcess[str]:
    env = {
        "PATH": os.environ["PATH"],
        "MEDULLA_JOBS_RAM_GIB": ram,
        "MEDULLA_JOBS_CPUS": cpus,
    }
    return subprocess.run(
        ["sh", str(SCRIPT), *args], env=env, capture_output=True, text=True, check=False
    )


@pytest.mark.spec("MEDULLA-CONTRACT-R074.6")
def test_jobs_follow_the_memory_rule_and_refuse_bad_arguments() -> None:
    shapes = [
        (("14", "8"), "3"),
        (("16", "8"), "4"),
        (("64", "16"), "16"),
        (("3", "8"), "1"),
        (("247", "64"), "64"),
        (("32", "4"), "4"),
    ]
    for (ram, cpus), expected in shapes:
        out = _jobs(ram=ram, cpus=cpus)
        assert out.returncode == 0, out.stderr
        assert out.stdout.strip() == expected, (ram, cpus)
    assert (
        _jobs("--gib-per-job", "6", "--reserve-gib", "4", ram="40").stdout.strip()
        == "6"
    )
    for bad in (
        ["--nope"],
        ["--gib-per-job", "0"],
        ["--gib-per-job", "x"],
        ["--reserve-gib", "65"],
        ["--gib-per-job"],
    ):
        out = _jobs(*bad)
        assert out.returncode == 2, bad
        assert "CARGO_JOBS_BAD_ARGUMENT" in out.stderr
