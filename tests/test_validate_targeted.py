"""MEDULLA-CONTRACT-R083.2: `targeted` reruns only the recorded failures.

The bound tests feed a fixture store entry with mixed results and assert the
planned rerun sets (nextest by test id, pytest by node id), the printed
full-run command, the escaping of the nextest name filter, and that the exit
is green only when every rerun passes. The runners themselves are replaced
with recording fakes, so no cargo or pytest process is needed here.
"""

from __future__ import annotations

import pytest
import validate

pytestmark = pytest.mark.no_engine

MIXED_ENTRY = {
    "schema": validate.STORE_SCHEMA,
    "tree_sha": "sha-failures",
    "updated": "2026-12-12T00:00:00Z",
    "nextest": {
        "status": "failed",
        "archive": ".validate/nextest-sha-failures.tar.zst",
        "packages": ["medulla-types"],
        "tests": [
            {"id": "medulla_types::tests::a", "name": "tests::a", "status": "failed"},
            {"id": "medulla_types::tests::b", "name": "tests::b", "status": "passed"},
            {"id": "medulla_types::tests::c", "name": "tests::c", "status": "failed"},
        ],
    },
    "pytest": {
        "status": "failed",
        "tests": [
            {"nodeid": "tests/test_a.py::test_ok", "status": "passed"},
            {"nodeid": "tests/test_a.py::test_bad", "status": "failed"},
            {"nodeid": "tests/test_b.py::test_errored", "status": "error"},
        ],
    },
}


@pytest.fixture
def recording_repo(tmp_path, monkeypatch):
    """A temp repo whose store holds MIXED_ENTRY; every runner call is recorded."""

    validate.save_store(tmp_path, {"sha-failures": MIXED_ENTRY})
    # The full run's archive of this tree exists, as it would in a repo.
    archive = tmp_path / ".validate" / "nextest-sha-failures.tar.zst"
    archive.parent.mkdir(parents=True, exist_ok=True)
    archive.write_bytes(b"archived test build")
    calls: list[list[str]] = []
    results = {"code": 0}

    def fake_run(command, root, env=None):
        calls.append(list(command))
        return results["code"]

    monkeypatch.setattr(validate, "_run", fake_run)
    return tmp_path, calls, results


@pytest.mark.spec("MEDULLA-CONTRACT-R083.2")
def test_targeted_reruns_only_the_recorded_failures_and_prints_the_full_command(
    recording_repo, capsys
):
    root, calls, _ = recording_repo
    code = validate.run_targeted(root, workers=None, pytest_extra=[])
    assert code == 0

    out = capsys.readouterr().out
    assert validate.FULL_COMMAND in out

    # One nextest run and one pytest run, each naming only the failures.
    nextest_calls = [c for c in calls if "nextest" in c]
    pytest_calls = [c for c in calls if "pytest" in c]
    assert len(nextest_calls) == 1
    assert len(pytest_calls) == 1

    expression = nextest_calls[0][nextest_calls[0].index("--filterset") + 1]
    assert "tests::a" in expression and "tests::c" in expression
    assert "tests::b" not in expression
    assert "--archive-file" in nextest_calls[0]
    assert "--no-tests=error" in nextest_calls[0]
    assert "-p" in nextest_calls[0] and "medulla-types" in nextest_calls[0]

    nodeids = [a for a in pytest_calls[0] if a.startswith("tests/")]
    assert nodeids == ["tests/test_a.py::test_bad", "tests/test_b.py::test_errored"]


@pytest.mark.spec("MEDULLA-CONTRACT-R083.2")
def test_targeted_exits_green_only_when_every_rerun_passes(recording_repo, capsys):
    root, calls, results = recording_repo

    # A failing nextest rerun keeps the exit non-zero; pytest still reruns.
    results["code"] = 101
    code = validate.run_targeted(root, workers=None, pytest_extra=[])
    assert code != 0
    assert len([c for c in calls if "pytest" in c]) == 1
    assert validate.FULL_COMMAND in capsys.readouterr().out

    # No recorded results at all: the refusal, exit 2, nothing runs.
    empty = root.parent / (root.name + "-empty")
    empty.mkdir()
    calls.clear()
    code = validate.run_targeted(empty, workers=None, pytest_extra=[])
    assert code == 2
    assert calls == []


@pytest.mark.spec("MEDULLA-CONTRACT-R083.2")
def test_the_nextest_filter_anchors_and_escapes_every_name():
    expression = validate.nextest_filter_expr(["tests::a", "weird(name$x+y)"])
    # Each name appears in escaped, anchored form: nothing else can match.
    assert expression == "test(/(^tests::a$|^weird\\(name\\$x\\+y\\)$)/)"
