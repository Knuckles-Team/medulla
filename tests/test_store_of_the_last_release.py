"""A store that holds every kind of record of the last release of the earlier format.

Spec row: MEDULLA-DURABLE-KERNEL-R070.6. The last release of the earlier store format
fills a store through its own server and client, and reads each record twice. What
differs between those two reads is a clock or a counter, not a record. This build
refuses a start and the store commands on that store and changes no file of it. The
same release then reads every record again, with the same answers.

`scripts/fetch_last_release.py <dir>` prepares the release. Point
`MEDULLA_PREVIOUS_PATCH_BINARY` at `<dir>/medulla/_bin/medulla-server`. With
`MEDULLA_REQUIRE_LAST_RELEASE=1`, as the CI gate sets it, a missing input fails the test
instead of skipping it. The store must not lie under `/tmp`; pass `--basetemp`.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from collections.abc import Iterator
from pathlib import Path
from typing import Any, NoReturn

import pytest
from _earlier_store import assert_refused
from conftest import find_server_binary, server_timeout, strict_server_env

pytestmark = [
    pytest.mark.no_engine,  # The case owns its engines on its own store.
    pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R070.6"),
]

STAGE = Path(__file__).resolve().parent / "_last_release_store.py"
PREVIOUS_ENV = "MEDULLA_PREVIOUS_PATCH_BINARY"
REQUIRE_ENV = "MEDULLA_REQUIRE_LAST_RELEASE"


def _missing(reason: str) -> NoReturn:
    if os.environ.get(REQUIRE_ENV, "").strip() == "1":
        raise pytest.fail.Exception(f"{REQUIRE_ENV}=1 but {reason}")
    raise pytest.skip.Exception(reason)


def _previous() -> Path:
    named = os.environ.get(PREVIOUS_ENV, "").strip()
    if not named or not os.path.isfile(named):
        _missing(f"{PREVIOUS_ENV} names no file; run scripts/fetch_last_release.py")
    return Path(named).resolve()


def _run(verb: str, binary: str, root: Path, client: Path) -> Any:
    """Run one stage against `binary`, with the client package under `client`."""

    env = dict(os.environ)
    env["PYTHONPATH"] = str(client)
    env["LD_LIBRARY_PATH"] = str(client / "medulla" / "_bin")
    answers = root / f"{verb}.json"
    answers.unlink(missing_ok=True)
    stage = subprocess.run(
        [sys.executable, str(STAGE), verb, binary, str(root), str(answers)],
        capture_output=True,
        text=True,
        env=env,
        timeout=server_timeout() + 300,
    )
    log = answers.with_suffix(".log")
    tail = log.read_text(errors="replace")[-1500:] if log.exists() else ""
    assert stage.returncode == 0, f"{verb}: {stage.stderr[-4000:]}\n{tail}"
    return json.loads(answers.read_text())


def _leaves(value: Any, path: str) -> Iterator[tuple[str, Any]]:
    if isinstance(value, dict):
        for key, item in value.items():
            yield from _leaves(item, f"{path}.{key}" if path else key)
        if not value:
            yield f"{path}.empty", True
    elif isinstance(value, list):
        yield f"{path}.length", len(value)
        for index, item in enumerate(value):
            yield from _leaves(item, f"{path}.{index}")
    else:
        yield path, value


def _differences(before: dict[str, Any], after: dict[str, Any]) -> set[str]:
    """What `after` changed, lost or added (`+`) to the answers in `before`."""

    found = {f"+{name}" for name in after.keys() - before.keys()}
    for name, answer in before.items():
        if _holds(answer) and not _holds(after.get(name, {})):
            found.add(f"{name}: lost")
            continue
        then = dict(_leaves(answer, ""))
        now = dict(_leaves(after.get(name), ""))
        for path, value in then.items():
            if path not in now or now[path] != value:
                found.add(f"{name}: {path}")
        found |= {f"{name}: +{path}" for path in now.keys() - then.keys()}
    return found


def _holds(answer: dict[str, Any]) -> bool:
    return "ok" in answer and answer["ok"] not in (None, [], {}, "")


def test_every_kind_of_the_earlier_format_is_refused_and_kept(tmp_path: Path) -> None:
    earlier = _previous()
    client = earlier.parents[2]
    current = find_server_binary()
    assert current, "no server of this build"

    _run("write", str(earlier), tmp_path, client)
    first = _run("read", str(earlier), tmp_path, client)
    before = _run("read", str(earlier), tmp_path, client)
    held = {name for name, answer in before.items() if _holds(answer)}
    assert len(held) > 40, "the last release filled its store"

    persist, state = tmp_path / "persist", tmp_path / "security"
    env = strict_server_env(
        str(state), auth_secret="test-last-release-secret", persist_dir=str(persist)
    )  # sanitizer:ignore — test-only value
    start = [current, "--socket-path", str(tmp_path / "current.sock")]
    assert_refused(current, persist, start, {**os.environ, **env}, state)

    after = _run("read", str(earlier), tmp_path, client)
    assert _differences(before, after) <= _differences(first, before)
    assert {name for name, answer in after.items() if _holds(answer)} == held
