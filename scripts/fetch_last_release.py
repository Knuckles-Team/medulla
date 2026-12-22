#!/usr/bin/env python3
"""Fetch the last published release for the store comparison.

Spec: MEDULLA-DURABLE-KERNEL-R070.6. The last release is the newest published
one that is not above the version of this tree. pip checks the wheel against the digest
of the index. It needs only the standard library and pip.

Usage: fetch_last_release.py <output-dir>
Unpacks the wheel, so the server is `<output-dir>/medulla/_bin/medulla-server`.
"""

from __future__ import annotations

import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

import tomllib

ROOT = Path(__file__).resolve().parents[1]


def main() -> None:
    output = Path(sys.argv[1]).resolve()
    output.mkdir(parents=True)
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    requirement = f"medulla<={manifest['package']['version']}"
    with tempfile.TemporaryDirectory(dir=output.parent) as wheels:
        pip = [sys.executable, "-m", "pip", "--disable-pip-version-check", "-q"]
        only = ["--no-deps", "--only-binary", ":all:"]
        download = [*pip, "download", *only, "-d", wheels, requirement]
        subprocess.run(download, check=True)
        (wheel,) = Path(wheels).glob("*.whl")
        with zipfile.ZipFile(wheel) as archive:
            archive.extractall(output)
    server = output / "medulla" / "_bin" / "medulla-server"
    server.chmod(0o755)
    print(f"{wheel.name} ready under {output}")


if __name__ == "__main__":
    main()
