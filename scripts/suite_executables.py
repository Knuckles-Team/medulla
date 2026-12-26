#!/usr/bin/env python3
"""Build the Rust executables the Python suite runs beside the engine binary.

Some Python tests prove a fact the engine's own unit tests print (a projection, a
derived state) or compare the wire vectors a Rust example emits. The suite never
compiles: CI builds these executables in the job that builds the engine and ships them
in the same artifact, and ``MEDULLA_SUITE_EXECUTABLES`` names their directory. Without
it the test helper runs this build itself, a no-op when the tree is unchanged.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DESTINATION = ROOT / "target-isolated" / "debug" / "suite-executables"

#: Executable name -> the cargo selection that builds it.
EXECUTABLES: dict[str, tuple[str, ...]] = {
    "medulla-handler-ingest": ("test", "--no-run", "-p", "medulla-handler-ingest", "--lib"),
    "medulla-core-lifecycle": (
        "test",
        "--no-run",
        "-p",
        "medulla-core-lifecycle",
        "--lib",
    ),
    "emit_wire_vectors": (
        "build",
        "-p",
        "medulla-capabilities",
        "--features",
        "contract-schema,canonical-ledger",
        "--example",
        "emit_wire_vectors",
    ),
}


def built_executable(messages: str) -> Path:
    """The one executable cargo's JSON messages report."""
    found = [
        message["executable"]
        for message in map(json.loads, messages.splitlines())
        if message.get("reason") == "compiler-artifact" and message.get("executable")
    ]
    if len(found) != 1:
        raise SystemExit(f"expected one built executable, cargo reported {found}")
    return Path(found[0])


def build(name: str, destination: Path = DESTINATION) -> Path:
    """Build ``name`` and place it in ``destination``."""
    done = subprocess.run(
        ["cargo", *EXECUTABLES[name], "--locked", "--message-format=json"],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        text=True,
        check=False,
    )
    if done.returncode != 0:
        raise SystemExit(f"building {name} failed with status {done.returncode}")
    destination.mkdir(parents=True, exist_ok=True)
    placed = destination / name
    staged = destination / f".{name}.{os.getpid()}"
    shutil.copy2(built_executable(done.stdout), staged)
    staged.replace(placed)
    return placed


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("names", nargs="*", default=sorted(EXECUTABLES))
    for name in parser.parse_args(argv).names:
        print(build(name))
    return 0


if __name__ == "__main__":
    sys.exit(main())
