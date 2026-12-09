"""MEDULLA-CONTRACT-R079.1: the compiler-cache size follows the device disk."""

from __future__ import annotations

import os
import subprocess
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "sccache_env.sh"


def _size(
    *args: str,
    free: str | None = None,
    fraction: str | None = None,
    floor: str | None = None,
    reserve: str | None = None,
) -> subprocess.CompletedProcess[str]:
    env = {"PATH": os.environ["PATH"], "HOME": os.environ.get("HOME", "/root")}
    if free is not None:
        env["MEDULLA_SCCACHE_FREE_GIB"] = free
    if fraction is not None:
        env["MEDULLA_SCCACHE_FRACTION"] = fraction
    if floor is not None:
        env["MEDULLA_SCCACHE_FLOOR_GIB"] = floor
    if reserve is not None:
        env["MEDULLA_SCCACHE_RESERVE_GIB"] = reserve
    return subprocess.run(
        ["sh", str(SCRIPT), *args], env=env, capture_output=True, text=True, check=False
    )


@pytest.mark.spec("MEDULLA-CONTRACT-R079")
@pytest.mark.spec("MEDULLA-CONTRACT-R079.1")
def test_the_size_clamps_between_floor_and_reserve_and_the_export_form_sources() -> (
    None
):
    # The same checkout scales with the device: a laptop's free disk and a build
    # server's free disk get different sizes with no per-host tuning.
    assert _size(free="120").stdout.strip() == "30"  # laptop: min(30, 110), floor 2
    assert _size(free="510").stdout.strip() == "127"  # build server: min(127.5, 500)
    assert (
        _size(free="2000").stdout.strip() == "500"
    )  # big disk: the fraction caps growth
    # The reserve caps growth below the fraction, and the floor wins on a tiny
    # disk where the reserve would push the size negative.
    assert _size(free="40").stdout.strip() == "10"
    assert _size(free="8").stdout.strip() == "2"
    # The fraction and the floor are arguments and env overrides alike.
    assert _size("--fraction", "0.1", free="120").stdout.strip() == "12"
    assert _size(fraction="0.5", free="120").stdout.strip() == "60"
    assert _size("--floor-gib", "20", free="60").stdout.strip() == "20"
    assert _size("--reserve-gib", "60", free="70").stdout.strip() == "10"
    # An explicit argument wins over the env override.
    assert _size("--free-gib", "200", free="120").stdout.strip() == "50"
    # The export form is a sourceable line; the plain form is the bare integer.
    assert (
        _size("--export", free="120").stdout.strip() == "export SCCACHE_CACHE_SIZE=30G"
    )
    for bad in (
        ["--nope"],
        ["--fraction", "x"],
        ["--fraction", "2"],
        ["--fraction", "0.04"],
        ["--fraction"],
        ["--floor-gib", "-1"],
        ["--floor-gib", "65"],
        ["--reserve-gib", "65"],
        ["--free-gib", "1048577"],
        ["--cache-dir"],
    ):
        out = _size(*bad)
        assert out.returncode == 2, bad
        assert "SCCACHE_ENV_BAD_ARGUMENT" in out.stderr
