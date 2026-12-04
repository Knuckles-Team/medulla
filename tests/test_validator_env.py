"""MEDULLA-CONTRACT-R075.9: the shared validator's build environment."""

from __future__ import annotations

import os
import subprocess
from pathlib import Path

import pytest

pytestmark = pytest.mark.no_engine

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "validator_env.sh"


def _source(env: dict[str, str]) -> subprocess.CompletedProcess[str]:
    probe = (
        f'source "{SCRIPT}" || exit $?; '
        'echo "WRAPPER=${RUSTC_WRAPPER-unset}"; '
        'echo "CARGO_WRAPPER=${CARGO_BUILD_RUSTC_WRAPPER-unset}"; '
        'echo "SCCACHE=${SCCACHE_DIR-unset}"; '
        'echo "INCREMENTAL=$CARGO_INCREMENTAL"'
    )
    base = {"PATH": os.environ["PATH"]}
    return subprocess.run(
        ["bash", "-c", probe],
        env={**base, **env},
        capture_output=True,
        text=True,
        check=False,
    )


def _stat_shim(directory: Path, filesystem: str) -> dict[str, str]:
    """A `stat` that reports one file-system type, so no test depends on the host."""
    shim = directory / "stat"
    shim.write_text(f"#!/bin/sh\necho {filesystem}\n")
    shim.chmod(0o755)
    return {"PATH": f"{directory}:{os.environ['PATH']}"}


@pytest.mark.spec("MEDULLA-CONTRACT-R075.9")
def test_the_env_unsets_the_wrapper_and_refuses_a_tmpfs_or_unset_tmpdir(
    tmp_path: Path,
) -> None:
    disk = tmp_path / "disk"
    disk.mkdir()
    ok = _source(
        {
            **_stat_shim(tmp_path, "ext4"),
            "TMPDIR": str(disk),
            "RUSTC_WRAPPER": "sccache",
            "CARGO_BUILD_RUSTC_WRAPPER": "sccache",
            "SCCACHE_DIR": "/x",
            "CARGO_INCREMENTAL": "1",
        }
    )
    assert ok.returncode == 0, ok.stderr
    assert "WRAPPER=unset" in ok.stdout
    assert "CARGO_WRAPPER=unset" in ok.stdout
    assert "SCCACHE=unset" in ok.stdout
    assert "INCREMENTAL=0" in ok.stdout
    unset = _source({})
    assert unset.returncode == 2
    assert "VALIDATOR_ENV_TMPDIR_ON_TMPFS:" in unset.stderr
    for kind in ("tmpfs", "ramfs"):
        refused = _source(
            {**_stat_shim(tmp_path, kind), "TMPDIR": str(disk)},
        )
        assert refused.returncode == 2, kind
        assert f"VALIDATOR_ENV_TMPDIR_ON_TMPFS: {disk}" in refused.stderr
