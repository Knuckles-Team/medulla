"""What a start and the store commands answer on a directory of another store format.

Spec row: MEDULLA-DURABLE-KERNEL-R070.10. The tests that hold a data directory of an
earlier release share these checks: every way in is refused by the name of the
format, and every file stays byte for byte as it was.
"""

from __future__ import annotations

import hashlib
import re
import subprocess
from pathlib import Path

from conftest import server_timeout

TOO_OLD = "STORE_FORMAT_TOO_OLD"
EARLIER_FORMAT = "the store has format 2"
ANSI = re.compile(r"\x1b\[[0-9;]*m")
# The one exception: the lock file names the process that asked last.
OURS = ("engine.lock",)


def contents(*roots: Path) -> dict[str, str]:
    """The digest of every file and the name of every folder below `roots`."""

    found: dict[str, str] = {}
    for root in roots:
        for path in sorted(root.rglob("*")):
            if path.name in OURS or path.is_socket():
                continue
            name = f"{root.name}/{path.relative_to(root)}"
            found[name] = (
                hashlib.sha256(path.read_bytes()).hexdigest()
                if path.is_file()
                else "folder"
            )
    return found


def stores(root: Path) -> set[str]:
    """The store files below the data directory `root`, as a refusal names them."""

    return {str(path.relative_to(root)) for path in root.rglob("*.redb")}


def answered(command: list[str], env: dict[str, str] | None = None) -> tuple[int, str]:
    """The exit code and the output of a command that must end by itself."""

    ended = subprocess.run(
        command, env=env, capture_output=True, text=True, timeout=server_timeout()
    )
    return ended.returncode, ANSI.sub("", ended.stdout + ended.stderr)


def assert_refused(
    binary: str, persist: Path, start: list[str], env: dict[str, str], *watched: Path
) -> None:
    """Every way into `persist` is refused by the format, and no file of it changes."""

    before = contents(persist, *watched)
    named = stores(persist)
    assert named, "the earlier release wrote no store"
    upgrade = [binary, "store-upgrade"]
    ways = {
        "start": (start, env),
        "start, migration off": (
            start,
            {**env, "MEDULLA_STORE_AUTO_MIGRATE": "false"},
        ),
        "inspect": ([*upgrade, "inspect", str(persist)], None),
        "apply": ([*upgrade, "apply", str(persist), "--confirm"], None),
    }
    for way, (command, environment) in ways.items():
        code, output = answered(command, environment)
        assert code == 1, (way, code, output)
        assert TOO_OLD in output, (way, output)
        assert EARLIER_FORMAT in output, (way, output)
        assert "needs an empty data directory" in output, (way, output)
        assert not {name for name in named if name not in output}, (way, output)
        assert contents(persist, *watched) == before, way
