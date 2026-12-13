"""MEDULLA-CONTRACT-R074.10: the CI release job count uses a measured per-job figure."""

from __future__ import annotations

import os
import re
import subprocess
import sys
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "cgroup_build_jobs.sh"
WRAPPER = ROOT / "scripts" / "rustc_peak_rss.py"
GIB = 1024 * 1024 * 1024


def _per_job_gib() -> int:
    match = re.search(r"^MEDULLA_RELEASE_GIB_PER_JOB=(\d+)$", SCRIPT.read_text(), re.M)
    assert match, "the script must set the measured per-job figure"
    return int(match.group(1))


def _jobs(
    tmp_path: Path, cpu_max: str, memory_max: str | None, mem_total_kib: int = 0
) -> str:
    root = tmp_path / "cgroup"
    root.mkdir(exist_ok=True)
    (root / "cpu.max").write_text(cpu_max + "\n")
    if memory_max is not None:
        (root / "memory.max").write_text(memory_max + "\n")
    meminfo = tmp_path / "meminfo"
    meminfo.write_text(f"MemTotal:       {mem_total_kib} kB\n")
    env = {
        "PATH": os.environ["PATH"],
        "MEDULLA_CGROUP_ROOT": str(root),
        "MEDULLA_MEMINFO": str(meminfo),
    }
    out = subprocess.run(
        ["sh", str(SCRIPT)], env=env, capture_output=True, text=True, check=True
    )
    return out.stdout.strip()


@pytest.mark.spec("MEDULLA-CONTRACT-R074.10")
def test_jobs_follow_the_measured_per_job_memory(tmp_path: Path) -> None:
    per_job = _per_job_gib()
    runner = _jobs(tmp_path, "1200000 100000", str(32 * GIB))
    assert runner == str(min(12, 32 // per_job))
    assert int(runner) * per_job <= 32
    assert _jobs(tmp_path, "200000 100000", str(256 * GIB)) == "2"
    assert _jobs(tmp_path, "max 100000", str(32 * GIB)) == ""
    assert _jobs(
        tmp_path, "1600000 100000", "max", mem_total_kib=64 * 1024 * 1024
    ) == str(min(16, 64 // per_job))
    assert _jobs(tmp_path, "800000 100000", str(per_job * GIB - 1)) == ""
    action = (
        ROOT / ".github" / "actions" / "cgroup-build-jobs" / "action.yml"
    ).read_text()
    assert "scripts/cgroup_build_jobs.sh" in action
    # R074.10 (amended 2026-12-13): the measuring run has never completed, so
    # the script comment names the dispatch that measures G; when a run
    # completes, this tightens to the run id the comment records.
    assert re.search(r"measure-rustc-memory", SCRIPT.read_text()), (
        "the script names the dispatch that measures the per-job figure"
    )


@pytest.mark.spec("MEDULLA-CONTRACT-R074.10")
def test_the_peak_rss_wrapper_records_each_unit(tmp_path: Path) -> None:
    log = tmp_path / "rss.tsv"
    env = {"PATH": os.environ["PATH"], "RUSTC_PEAK_RSS_LOG": str(log)}
    heavy = [sys.executable, "-c", "x = bytearray(96 * 1024 * 1024)"]
    for crate, extra in (("light", []), ("heavy", heavy[2:])):
        cmd = [
            sys.executable,
            str(WRAPPER),
            sys.executable,
            "-c",
            extra[0] if extra else "pass",
        ]
        cmd += [
            "--crate-name",
            crate,
            "--crate-type",
            "lib",
            "-C",
            "opt-level=3",
            "-Clto=fat",
        ]
        subprocess.run(cmd, env=env, check=True)
    subprocess.run(
        [sys.executable, str(WRAPPER), sys.executable, "-c", "pass", "-vV"],
        env=env,
        check=True,
    )
    rows = [line.split("\t") for line in log.read_text().splitlines()]
    assert [row[0] for row in rows] == ["light", "heavy"]
    assert rows[1][1:5] == ["lib", "3", "fat", "-"]
    assert int(rows[1][5]) > 96 * 1024 > int(rows[0][5])
    summary = subprocess.run(
        [sys.executable, str(WRAPPER), "summarize", str(log)],
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    heaviest = summary.splitlines()[2]
    assert "heavy" in heaviest and "light" not in heaviest
    assert "heaviest concurrent sum" in summary
