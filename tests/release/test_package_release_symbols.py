"""The symbol archive is portable and deterministic (MEDULLA-CONTRACT-R060.2)."""

from __future__ import annotations

import io
import subprocess
import sys
import tarfile
from pathlib import Path

import pytest

pytestmark = [pytest.mark.no_engine]

ROOT = Path(__file__).resolve().parents[2]
SCRIPTS = ROOT / "scripts"
EPOCH = 1700000000


def _write(symbols: Path) -> bytes:
    done = subprocess.run(
        [
            sys.executable,
            str(SCRIPTS / "write_deterministic_tar.py"),
            str(symbols),
            str(EPOCH),
        ],
        capture_output=True,
    )
    assert done.returncode == 0, done.stderr
    return done.stdout


# spec: MEDULLA-CONTRACT-R060.2
@pytest.mark.spec("MEDULLA-CONTRACT-R060.2")
def test_the_writer_sorts_and_normalises_every_member(tmp_path: Path) -> None:
    symbols = tmp_path / "symbols"
    (symbols / "sub").mkdir(parents=True)
    (symbols / "z.debug").write_bytes(b"z")
    (symbols / "a.debug").write_bytes(b"a")
    (symbols / "sub" / "m.debug").write_bytes(b"m")

    first = _write(symbols)
    second = _write(symbols)
    assert first == second, "one input must yield one archive"

    with tarfile.open(fileobj=io.BytesIO(first)) as tar:
        names = tar.getnames()
        members = tar.getmembers()
    assert names[0] == "."
    assert names[1:] == sorted(names[1:])
    assert names[1:] == ["a.debug", "sub", "sub/m.debug", "z.debug"]
    for member in members:
        assert member.mtime == EPOCH
        assert member.uid == 0 and member.gid == 0
        assert member.uname == "" and member.gname == ""
    with tarfile.open(fileobj=io.BytesIO(first)) as tar:
        payload = tar.extractfile("sub/m.debug")
        assert payload is not None
        assert payload.read() == b"m"


# spec: MEDULLA-CONTRACT-R060.2
@pytest.mark.spec("MEDULLA-CONTRACT-R060.2")
def test_the_packaging_script_uses_no_gnu_only_tools() -> None:
    script = (SCRIPTS / "package_release_symbols.sh").read_text(encoding="utf-8")
    # Every flag below is GNU-only; the macOS runners carry BSD tar, which
    # rejected them and cost the macos-aarch64 leg of dispatch run 48022692762.
    for flag in (
        "--sort=name",
        "--owner=",
        "--group=",
        "--numeric-owner",
        "--mtime=",
        "sha256sum",
    ):
        assert flag not in script, f"GNU-only tool in a cross-platform step: {flag}"
    assert "write_deterministic_tar.py" in script
    assert "zstd -19" in script
