"""Every kind of record the last release stored reads and changes on this build.

Spec row: MEDULLA-DURABLE-KERNEL-R070.6. The last published release fills a store
through its own server and client, and reads each record twice. What differs between
those two reads is a clock or a counter, not a record. This build then opens the same
store, reads every record, changes each kind once and reads again after a restart. An
answer may gain a field. A changed or missing value fails, unless `DIFFERENCES` names it
for that release.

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
from conftest import find_server_binary, server_timeout

import medulla

pytestmark = [
    pytest.mark.no_engine,  # The case owns its engines on its own store.
    pytest.mark.spec("MEDULLA-DURABLE-KERNEL-R070.6"),
]

STAGE = Path(__file__).resolve().parent / "_last_release_store.py"
PREVIOUS_ENV = "MEDULLA_PREVIOUS_PATCH_BINARY"
REQUIRE_ENV = "MEDULLA_REQUIRE_LAST_RELEASE"

# The reads that ask for something the store does not hold or the caller may not see.
NOTHING = {
    "read change-next",
    "read memory 3",
    "read value c",
    "read mine of agent:proposer",
    "read graph as agent:stranger",
    "read workflow 2",
    "read papers-mine 2 of usr:member",
    "read papers-ours 2 of usr:member",
    # A memory document of 3.3.5 has no owner until its writer saves it again.
    "read diary of usr:member",
    "read paper private of usr:second",
    "read papers-mine 1 of usr:second",
    "read papers-mine 2 of usr:second",
    "read papers-ours 2 of usr:second",
    "read diary of usr:second",
    "read colour of usr:second",
}
# The reads that the change stage changes.
CHANGED = {
    "read change-open",
    "read change-next",
    "read changes",
    "read memory None",
    "read memory 3",
    "read memories",
    "read queued",
    "read claimed",
    "read gap",
    "read capacity",
    "read reservation",
    "read hosts",
    "read servers",
    "read value c",
    "read series s1",
    "read series s2",
    "read stream",
    "read nodes",
    "read triples",
    "read chart",
    "read numbered",
    "read rights",
    "read graph as agent:reader",
    "read profile",
    "read profiles",
    "read schedule nightly",
    "read schedule once",
    "read schedules",
    "read branch",
    "read claim",
    "read workflow 2",
    "read paper open of usr:member",
    "read paper private of usr:member",
    "read papers-mine 2 of usr:member",
    "read papers-ours 2 of usr:member",
    "read weekly of usr:member",
    "read diary of usr:member",
    "read colour of usr:member",
    # The change stage makes edges and two decisions.
    "read edges",
    "+read decision route 2",
    "+read decision ranking 2",
    # What the second person sees of these changes.
    "read paper open of usr:second",
    "read papers-ours 2 of usr:second",
    "read weekly of usr:second",
}
# What a second person tries on the records of the first, and the answer of this build.
REFUSED = {
    "resume weekly": "SCHEDULE_NOT_OWNER",
    "save diary over None": "MEMSYNC_NAME_IN_USE",
    "save diary over 1": "MEMSYNC_NOT_AVAILABLE",
    "change private paper": "INVALID_ARGUMENT",
    "cancel item": "missing",
    "publish papers-mine": "INVALID_ARGUMENT",
}
# The fields this build adds to an answer of that release, by the reads that show them.
ADDED = {
    "ok.warnings.length": [
        "read mine of agent:worker",
        "read ours of agent:worker",
        "read ours of agent:proposer",
        "read papers-mine 1 of usr:member",
        "read papers-ours 1 of usr:member",
        "read papers-ours 1 of usr:second",
    ],
    "ok.effect_receipt": [
        "read queued",
        "read claimed",
        "read deferred",
        "read cancelled",
        "read done",
    ],
    "ok.proposer_tenant": [
        "read change-open",
        "read change-approved",
        "read change-revoked",
    ],
    "ok.0.proposer_tenant": ["read changes"],
    "ok.1.proposer_tenant": ["read changes"],
    "ok.2.proposer_tenant": ["read changes"],
    "ok.commits.0.generation": ["read branch"],
    "ok.commit.generation": ["read branch version"],
    "ok.claim.proof_standing": ["read claim"],
    "ok.record.outcome.ranked_total": ["read decision ranking 1"],
    "ok.transitions.length": ["read capacity"],
    "ok.transitions.0.lease_id": ["read capacity"],
    "ok.transitions.0.entries.length": ["read capacity"],
}
# The documented differences per release, as `read name: path`.
DIFFERENCES: dict[str, set[str]] = {
    "3.3.5": {
        "read capacity: ok.leases.0.state",
        "read reservation: ok.record.tombstone",
        "read reservation: ok.tombstone",
        # A stored query one may not see answers as a name that does not exist.
        "read mine of agent:proposer: error",
        # A schedule of 3.3.5 names no agent and waits for its owner. A paused one is
        # paused again once its owner is recorded.
        "read schedule nightly: ok.state",
        "read schedule once: ok.state",
        "read schedules: ok.schedules.0.state",
        "read schedules: ok.schedules.1.state",
        "read schedules: ok.schedules.2.state",
        "read weekly of usr:member: ok.state",
        "read weekly of usr:second: ok.state",
        "read papers-mine 1 of usr:second: error",
        # The last release did not store who submitted an item, so only a holder of the
        # right to read all items sees an older one (MEDULLA-IDENTITY-R763.4).
        "read item of usr:member: lost",
        "read item of usr:second: lost",
    }
}


def _missing(reason: str) -> NoReturn:
    if os.environ.get(REQUIRE_ENV, "").strip() == "1":
        raise pytest.fail.Exception(f"{REQUIRE_ENV}=1 but {reason}")
    raise pytest.skip.Exception(reason)


def _previous() -> Path:
    named = os.environ.get(PREVIOUS_ENV, "").strip()
    if not named or not os.path.isfile(named):
        _missing(f"{PREVIOUS_ENV} names no file; run scripts/fetch_last_release.py")
    return Path(named).resolve()


def _run(verb: str, binary: str, root: Path, client: Path | None = None) -> Any:
    """Run one stage against `binary`, with the client package under `client`."""

    env = dict(os.environ)
    if client:
        env["PYTHONPATH"] = str(client)
        env["LD_LIBRARY_PATH"] = str(client / "medulla" / "_bin")
    else:
        # The stage takes the client this test imports.
        ours = [str(Path(medulla.__file__).resolve().parents[1])]
        env["PYTHONPATH"] = os.pathsep.join(ours + sys.path[1:])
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


def _refusal(answer: dict[str, Any]) -> str:
    """The code of a refusal, or the outcome of an answer that did nothing."""

    if "error" in answer:
        return str(answer["error"]).split(":")[0]
    return str(answer["ok"].get("outcome", answer["ok"]))


def _release_of(client: Path) -> str:
    (named,) = client.glob("medulla-*.dist-info")
    return named.name.removeprefix("medulla-").removesuffix(".dist-info")


def test_every_kind_reads_and_changes(tmp_path: Path) -> None:
    binary = _previous()
    client = binary.parents[2]
    current = find_server_binary()
    assert current, "no server of this build"

    _run("write", str(binary), tmp_path, client)
    first = _run("read", str(binary), tmp_path, client)
    before = _run("read", str(binary), tmp_path, client)
    empty = {name for name, answer in before.items() if not _holds(answer)}
    assert empty == NOTHING, "each read of the last release must hold a record"
    noise = _differences(first, before)

    after = _run("read", current, tmp_path)
    documented = DIFFERENCES.get(_release_of(client), set()) | {
        f"{name}: +{path}" for path, names in ADDED.items() for name in names
    }
    found = _differences(before, after) - noise
    assert found == documented, {
        name: (before[name], after.get(name))
        for name in {item.split(": ")[0] for item in found ^ documented}
    }

    attempts = _run("intrude", current, tmp_path)
    assert {name: _refusal(answer) for name, answer in attempts.items()} == REFUSED
    kept = _run("read", current, tmp_path)
    taken = _differences(after, kept) - noise
    assert not taken, "a refused attempt of another person changes nothing"

    _run("change", current, tmp_path)
    changed = _run("read", current, tmp_path)
    names = {item.split(": ")[0] for item in _differences(after, changed) - noise}
    assert names == CHANGED, "each change must show, and nothing else may change"
