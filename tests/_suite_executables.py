"""Run the Rust executables the suite needs beside the engine binary.

``MEDULLA_SUITE_EXECUTABLES`` names the directory a caller already built them into
(``scripts/suite_executables.py``; CI ships it with the engine binary). Without it the
executable is built here.
"""

from __future__ import annotations

import os
import subprocess
from functools import cache
from pathlib import Path

import suite_executables

ROOT = Path(__file__).resolve().parents[1]

#: An exact unit test or an emitter is short work; only a hang reaches this.
RUN_TIMEOUT_SECONDS = 300


@cache
def suite_executable(name: str) -> Path:
    """The path of the executable ``name``."""
    prebuilt = os.environ.get("MEDULLA_SUITE_EXECUTABLES")
    if not prebuilt:
        return suite_executables.build(name)
    path = Path(prebuilt).resolve() / name
    assert os.access(path, os.X_OK), f"MEDULLA_SUITE_EXECUTABLES holds no {name}"
    return path


def crate_unit_test(crate: str, name: str) -> str:
    """Run one unit test of ``crate`` by its exact name and return what it printed.

    As under ``cargo test``, the working directory is the crate's."""
    package = ROOT / "crates" / crate
    done = subprocess.run(
        [str(suite_executable(crate)), "--exact", name, "--nocapture"],
        cwd=package,
        env={**os.environ, "CARGO_MANIFEST_DIR": str(package)},
        capture_output=True,
        text=True,
        timeout=RUN_TIMEOUT_SECONDS,
        check=False,
    )
    assert done.returncode == 0, f"{crate} {name} failed:\n{done.stdout}\n{done.stderr}"
    assert "test result: ok. 1 passed" in done.stdout, (
        f"{crate} has no test {name}:\n{done.stdout}"
    )
    return done.stdout
